//! Lecture du sol sous un liquide : terrain, bâtiments, barrages, murs minces.
//!
//! Chaque case prend le sommet de ce qui se dresse depuis le sol ; ce qui laisse passer l'eau
//! dessous (pont, balcon) est ignoré. Un mur plus mince qu'une case ferme l'arête qu'il coupe.

use glam::Vec3;
use se_physics::convert::{from_v, single, v};
use se_physics::rapier3d::parry::query::Ray;
use se_physics::rapier3d::parry::shape::ShapeType;
use se_physics::{CollisionLayer, Scenery3d};

use super::grid::FlowGrid;

/// Vide sous un objet à partir duquel l'eau passe (m).
const GAP: f32 = 0.3;
/// Côté d'un paquet de cases, pour ne tester que les objets proches.
const BIN: u32 = 16;

/// Boîte englobante d'un morceau de décor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn of(s: &Scenery3d) -> Self {
        let b = s.shape.compute_aabb(&s.pose);
        Self {
            min: from_v(b.mins),
            max: from_v(b.maxs),
        }
    }

    /// Clé d'ordre : un objet déplacé, ajouté ou retiré change la liste triée.
    pub fn key(&self) -> [u32; 6] {
        let (a, b) = (self.min, self.max);
        [a.x, a.y, a.z, b.x, b.y, b.z].map(f32::to_bits)
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

struct Piece<'a> {
    scenery: &'a Scenery3d,
    bounds: Bounds,
    /// Terrain : plein jusqu'en bas.
    ground: bool,
}

impl<'a> Piece<'a> {
    fn new(bounds: Bounds, scenery: &'a Scenery3d) -> Self {
        Self {
            scenery,
            bounds,
            ground: scenery.layer == CollisionLayer::Terrain
                || scenery.shape.shape_type() == ShapeType::HeightField,
        }
    }

    fn cast(&self, from: Vec3, dir: Vec3, length: f32) -> Option<f32> {
        let ray = Ray::new(v(from), v(dir));
        self.scenery
            .shape
            .cast_ray(&self.scenery.pose, &ray, length.into(), true)
            .map(single)
    }

    /// Bas et haut de l'objet à la verticale d'un point.
    fn column(&self, x: f32, z: f32) -> Option<(f32, f32)> {
        let b = &self.bounds;
        if x < b.min.x || x > b.max.x || z < b.min.z || z > b.max.z {
            return None;
        }
        let reach = b.max.y - b.min.y + 2.0;
        let above = b.max.y + 1.0;
        let top = above - self.cast(Vec3::new(x, above, z), Vec3::NEG_Y, reach)?;
        if self.ground {
            return Some((f32::NEG_INFINITY, top));
        }
        let below = b.min.y - 1.0;
        let bottom = self
            .cast(Vec3::new(x, below, z), Vec3::Y, reach)
            .map_or(b.min.y, |d| below + d);
        Some((bottom, top))
    }
}

/// Cases à relire (X puis Z, fin exclue).
pub(super) type Region = [std::ops::Range<u32>; 2];

/// Cases touchées par une boîte, avec une de marge.
pub(super) fn region_of(grid: &FlowGrid, origin: Vec3, b: &Bounds) -> Region {
    let span = |from: f32, to: f32, start: f32, count: u32| {
        let at = |v: f32| ((v - start) / grid.cell()).floor();
        let first = (at(from) - 1.0).clamp(0.0, count as f32) as u32;
        let last = (at(to) + 2.0).clamp(0.0, count as f32) as u32;
        first..last
    };
    let [w, h] = grid.size();
    [
        span(b.min.x, b.max.x, origin.x, w),
        span(b.min.z, b.max.z, origin.z, h),
    ]
}

/// Relit le sol et les murs de `region`. `origin` : coin le plus petit de la grille ; son
/// altitude sert de sol là où il n'y a rien. `bare` : cases dont le dessus est le terrain.
pub(super) fn read_bed(
    grid: &mut FlowGrid,
    origin: Vec3,
    scenery: &[(Bounds, Scenery3d)],
    region: &Region,
    bare: &mut [bool],
) {
    let [xs, zs] = region.clone();
    if xs.is_empty() || zs.is_empty() {
        return;
    }
    let cell = grid.cell();
    let corner =
        |x: u32, z: u32| Vec3::new(origin.x + x as f32 * cell, 0.0, origin.z + z as f32 * cell);
    let (low, high) = (corner(xs.start, zs.start), corner(xs.end + 1, zs.end + 1));
    let pieces: Vec<Piece<'_>> = scenery
        .iter()
        .filter(|(b, _)| {
            b.max.x >= low.x && b.min.x <= high.x && b.max.z >= low.z && b.min.z <= high.z
        })
        .map(|(bounds, scenery)| Piece::new(*bounds, scenery))
        .collect();
    let columns = (xs.end - xs.start).div_ceil(BIN);
    let rows = (zs.end - zs.start).div_ceil(BIN);
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); (columns * rows) as usize];
    for (bin, list) in bins.iter_mut().enumerate() {
        let (bx, bz) = (bin as u32 % columns, bin as u32 / columns);
        let from = corner(xs.start + bx * BIN, zs.start + bz * BIN);
        // Une case de plus : la voisine d'une arête.
        let size = (BIN + 1) as f32 * cell;
        list.extend(pieces.iter().enumerate().filter_map(|(i, p)| {
            let b = &p.bounds;
            (b.max.x >= from.x
                && b.min.x <= from.x + size
                && b.max.z >= from.z
                && b.min.z <= from.z + size)
                .then_some(i as u32)
        }));
    }
    let center = |x: u32, z: u32| {
        (
            origin.x + (x as f32 + 0.5) * cell,
            origin.z + (z as f32 + 0.5) * cell,
        )
    };
    let near = |x: u32, z: u32| {
        let bin = (z - zs.start) / BIN * columns + (x - xs.start) / BIN;
        bins[bin as usize].iter().map(|i| &pieces[*i as usize])
    };
    let cells: Vec<(u32, u32)> = zs
        .clone()
        .flat_map(|z| xs.clone().map(move |x| (x, z)))
        .collect();
    let beds = se_core::par_map(&cells, 256, |_, (x, z)| {
        let (px, pz) = center(*x, *z);
        let columns = near(*x, *z).filter_map(|p| Some((p.column(px, pz)?, p.ground)));
        ground(columns, origin.y)
    });
    let [w, h] = grid.size();
    for ((x, z), (bed, earth)) in cells.iter().zip(&beds) {
        grid.set_bed(*x, *z, bed - origin.y);
        if let Some(bare) = bare.get_mut((z * w + x) as usize) {
            *bare = *earth;
        }
    }
    let bed_of = |x: u32, z: u32| grid.bed(x.min(w - 1), z.min(h - 1)) + origin.y;
    let walls = se_core::par_map(&cells, 256, |_, (x, z)| {
        let (px, pz) = center(*x, *z);
        [(1, 0, Vec3::X), (0, 1, Vec3::Z)].map(|(dx, dz, dir)| {
            let foot = bed_of(*x, *z).max(bed_of(x + dx, z + dz)) + 0.05;
            near(*x, *z)
                .filter(|p| !p.ground && p.bounds.min.y <= foot && p.bounds.max.y >= foot)
                .filter_map(|p| {
                    let at = p.cast(Vec3::new(px, foot, pz), dir, cell)?;
                    let hit = Vec3::new(px, foot, pz) + dir * (at + 1e-3);
                    Some(p.column(hit.x, hit.z)?.1 - origin.y)
                })
                .max_by(f32::total_cmp)
        })
    });
    for ((x, z), walls) in cells.iter().zip(walls) {
        for (axis, top) in walls.into_iter().enumerate() {
            grid.set_wall(*x, *z, axis, top, None);
        }
    }
}

/// Hauteur du sol sous une rangée de points (X, à la profondeur `z`) ; `None` là où il n'y a
/// rien. Sert au relevé du fond de la mer.
pub(crate) fn tops(
    scenery: &[(Bounds, Scenery3d)],
    z: f64,
    xs: impl Iterator<Item = f64>,
) -> Vec<Option<f32>> {
    let row = z as f32;
    let pieces: Vec<Piece<'_>> = scenery
        .iter()
        .filter(|(b, _)| b.min.z <= row && b.max.z >= row)
        .map(|(bounds, scenery)| Piece::new(*bounds, scenery))
        .collect();
    xs.map(|x| {
        let columns = pieces
            .iter()
            .filter_map(|p| Some((p.column(x as f32, row)?, p.ground)));
        Some(ground(columns, f32::NEG_INFINITY).0).filter(|top| top.is_finite())
    })
    .collect()
}

/// Sommet de ce qui se dresse sans interruption depuis le sol, et s'il est de terre nue.
fn ground(columns: impl Iterator<Item = ((f32, f32), bool)>, none: f32) -> (f32, bool) {
    let mut parts: Vec<((f32, f32), bool)> = columns.collect();
    parts.sort_unstable_by(|a, b| a.0.0.total_cmp(&b.0.0));
    let mut top: Option<(f32, bool)> = None;
    for ((low, high), earth) in parts {
        match top {
            Some((t, _)) if low > t + GAP => break,
            Some((t, _)) if high <= t => {}
            _ => top = Some((high, earth)),
        }
    }
    top.unwrap_or((none, false))
}
