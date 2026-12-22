//! Phase 137 : étages. Les solides (dalles, marches, rampes, murs) sont lus en colonnes :
//! chaque cellule de la grille peut porter plusieurs sols superposés, en plus du sol naturel
//! ([`crate::Ground`]).
//!
//! Pour chaque cellule, le dessus d'un solide devient un sol si sa pente est marchable, si
//! l'agent y tient debout (`agent_height`), si aucun mur n'est plus près que son rayon et si
//! ses pieds ne dépassent pas dans le vide. Deux cellules voisines se touchent si leur
//! différence de hauteur ne dépasse pas `max_step` (une marche). Les sols d'une tuile sont
//! ensuite pavés de régions convexes comme le sol naturel : A*, hiérarchie, cache et
//! entonnoir servent tels quels à tous les étages.
//!
//! Une carte sans solide ne paie rien : aucun étage n'est créé et les chemins sont ceux de
//! la phase 28.

use std::collections::BTreeSet;

use glam::{Quat, Vec2, Vec3};

use crate::mesh::{CellRect, LOCAL_BITS, NONE, NavMesh, PolyId};

/// Deux surfaces à moins de cet écart (m) sont le même sol (dalle posée au ras du terrain).
const SAME_FLOOR: f32 = 0.02;

/// Solide du décor vu par la navigation : boîte orientée (dalle, marche, rampe, mur).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavSolid {
    /// Centre.
    pub center: Vec3,
    /// Demi-tailles.
    pub half: Vec3,
    /// Orientation.
    pub rotation: Quat,
}

impl NavSolid {
    /// Boîte alignée sur les axes, de `min` à `max`.
    #[must_use]
    pub fn from_min_max(min: Vec3, max: Vec3) -> Self {
        Self {
            center: (min + max) * 0.5,
            half: (max - min) * 0.5,
            rotation: Quat::IDENTITY,
        }
    }

    /// Boîte englobante `(min, max)`.
    #[must_use]
    pub fn aabb(&self) -> (Vec3, Vec3) {
        let ext = (self.rotation * Vec3::X).abs() * self.half.x
            + (self.rotation * Vec3::Y).abs() * self.half.y
            + (self.rotation * Vec3::Z).abs() * self.half.z;
        (self.center - ext, self.center + ext)
    }

    /// Intervalle vertical `[bas, haut]` du solide à la verticale de `p`, et cosinus de la
    /// pente de sa face supérieure.
    #[must_use]
    pub fn column(&self, p: Vec2) -> Option<(f32, f32, f32)> {
        let inv = self.rotation.inverse();
        let o = inv * (Vec3::new(p.x, self.center.y, p.y) - self.center);
        let d = inv * Vec3::Y;
        let (mut lo, mut hi, mut cos) = (f32::NEG_INFINITY, f32::INFINITY, 1.0);
        for axis in 0..3 {
            if d[axis].abs() < 1e-6 {
                if o[axis].abs() > self.half[axis] {
                    return None;
                }
                continue;
            }
            let a = (-self.half[axis] - o[axis]) / d[axis];
            let b = (self.half[axis] - o[axis]) / d[axis];
            lo = lo.max(a.min(b));
            if a.max(b) < hi {
                hi = a.max(b);
                cos = d[axis].abs();
            }
        }
        (hi > lo).then_some((self.center.y + lo, self.center.y + hi, cos))
    }
}

/// Solide préparé pour le balayage d'une tuile.
struct Prepared {
    solid: NavSolid,
    min: Vec3,
    max: Vec3,
    /// Boîte debout : `(sin, cos)` de son lacet.
    upright: Option<(f32, f32)>,
}

impl Prepared {
    fn new(solid: NavSolid) -> Self {
        let (min, max) = solid.aabb();
        let up = solid.rotation * Vec3::Y;
        let x = solid.rotation * Vec3::X;
        Self {
            solid,
            min,
            max,
            upright: (up.y.abs() > 0.9999).then_some((-x.z, x.x)),
        }
    }

    /// Distance horizontale de `p` à une boîte debout (0 dedans).
    fn distance(&self, p: Vec2, (s, c): (f32, f32)) -> f32 {
        let d = p - Vec2::new(self.solid.center.x, self.solid.center.z);
        let l = Vec2::new(d.x * c - d.y * s, d.x * s + d.y * c).abs();
        (l - Vec2::new(self.solid.half.x, self.solid.half.z))
            .max(Vec2::ZERO)
            .length()
    }

    fn column(&self, p: Vec2) -> Option<(f32, f32, f32)> {
        if p.x < self.min.x || p.x > self.max.x || p.y < self.min.z || p.y > self.max.z {
            return None;
        }
        match self.upright {
            Some(yaw) => (self.distance(p, yaw) <= 0.0).then_some((self.min.y, self.max.y, 1.0)),
            None => self.solid.column(p),
        }
    }
}

/// Solide proche d'une cellule.
#[derive(Clone, Copy)]
struct Hit {
    /// Distance horizontale au centre de la cellule.
    distance: f32,
    low: f32,
    high: f32,
    cos: f32,
    /// Le solide est à la verticale du centre de la cellule.
    covers: bool,
}

/// Sols superposés d'une tuile (colonnes de cellules, rangées bout à bout).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LevelTile {
    x0: usize,
    z0: usize,
    width: usize,
    /// Début de chaque colonne dans `heights` / `regions` (cellules + 1).
    start: Vec<u32>,
    /// Hauteurs marchables, croissantes dans une colonne.
    heights: Vec<f32>,
    /// Région de chaque sol.
    regions: Vec<u32>,
    /// Régions convexes de la tuile, tous étages confondus.
    pub(crate) rects: Vec<CellRect>,
}

impl LevelTile {
    fn column(&self, x: usize, z: usize) -> std::ops::Range<usize> {
        let i = (z - self.z0) * self.width + (x - self.x0);
        self.start[i] as usize..self.start[i + 1] as usize
    }

    /// Sol de la colonne le plus proche de `y`, à moins de `limit`.
    fn nearest(&self, x: usize, z: usize, y: f32, limit: f32) -> Option<usize> {
        self.column(x, z)
            .map(|i| (i, (self.heights[i] - y).abs()))
            .filter(|(_, d)| *d <= limit)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn free(&self, x: usize, z: usize, y: f32, limit: f32) -> Option<usize> {
        self.nearest(x, z, y, limit)
            .filter(|i| self.regions[*i] == NONE)
    }

    /// Pave les sols de régions rectangulaires continues (gloutonnes, ordre fixe).
    fn build_regions(&mut self, limit: f32, id_of: impl Fn(usize) -> Option<u32>) {
        self.regions = vec![NONE; self.heights.len()];
        self.rects.clear();
        if self.width == 0 {
            return;
        }
        let depth = (self.start.len() - 1) / self.width;
        let (bx1, bz1) = (self.x0 + self.width, self.z0 + depth);
        let mut cells: Vec<usize> = Vec::new();
        for z in self.z0..bz1 {
            for x in self.x0..bx1 {
                for first in self.column(x, z) {
                    if self.regions[first] != NONE {
                        continue;
                    }
                    let Some(id) = id_of(self.rects.len()) else {
                        return;
                    };
                    cells.clear();
                    cells.push(first);
                    let mut x1 = x + 1;
                    while x1 < bx1 {
                        let y = self.heights[cells[cells.len() - 1]];
                        let Some(i) = self.free(x1, z, y, limit) else {
                            break;
                        };
                        cells.push(i);
                        x1 += 1;
                    }
                    let columns = x1 - x;
                    let mut z1 = z + 1;
                    'rows: while z1 < bz1 {
                        let row = cells.len();
                        for (k, xx) in (x..x1).enumerate() {
                            let above = self.heights[cells[row - columns + k]];
                            let found = self.free(xx, z1, above, limit).filter(|i| {
                                k == 0
                                    || (self.heights[*i] - self.heights[cells[row + k - 1]]).abs()
                                        <= limit
                            });
                            let Some(i) = found else {
                                cells.truncate(row);
                                break 'rows;
                            };
                            cells.push(i);
                        }
                        z1 += 1;
                    }
                    for i in &cells {
                        self.regions[*i] = id;
                    }
                    self.rects.push(CellRect {
                        x0: x as u32,
                        z0: z as u32,
                        x1: x1 as u32,
                        z1: z1 as u32,
                    });
                }
            }
        }
    }
}

/// Un sol sous les pieds : hauteur, région, rang dans la colonne (0 = sol naturel).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spot {
    pub(crate) height: f32,
    pub(crate) region: u32,
    pub(crate) rank: u32,
}

/// Point posé sur le navmesh, à un étage donné.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavPoint {
    /// Position dans le plan (x, z).
    pub position: Vec2,
    /// Hauteur du sol.
    pub height: f32,
    /// Région.
    pub poly: PolyId,
    pub(crate) rank: u32,
}

impl NavPoint {
    /// Position dans le monde.
    #[must_use]
    pub fn world(&self) -> Vec3 {
        Vec3::new(self.position.x, self.height, self.position.y)
    }
}

impl NavMesh {
    /// `true` si des solides créent des sols au-dessus ou au-dessous du sol naturel.
    #[must_use]
    pub fn has_levels(&self) -> bool {
        !self.solids.is_empty()
    }

    /// Solides connus, par clé.
    #[must_use]
    pub fn solids(&self) -> &std::collections::BTreeMap<u64, NavSolid> {
        &self.solids
    }

    /// Différence de hauteur franchie d'une cellule à sa voisine.
    pub(crate) fn step_limit(&self) -> f32 {
        self.config.max_step + 1e-3
    }

    pub(crate) fn column_count(&self) -> u32 {
        (self.tiles_x * self.tiles_z) as u32
    }

    fn level_tile_of(&self, x: usize, z: usize) -> Option<&LevelTile> {
        let tc = self.config.tile_cells as usize;
        self.levels
            .get((z / tc) * self.tiles_x + x / tc)?
            .as_deref()
    }

    fn cell_ground(&self, x: usize, z: usize) -> f32 {
        let c = self.cell_center(x, z);
        self.ground.height(c.x, c.y)
    }

    /// Rayon d'influence d'un solide autour d'une cellule.
    fn solid_reach(&self) -> f32 {
        self.config.agent_radius + self.config.cell_size * 0.2
    }

    /// Colonnes de tuiles touchées par un solide.
    pub(crate) fn solid_tiles(&self, solid: &NavSolid, out: &mut BTreeSet<u32>) {
        let (min, max) = solid.aabb();
        let reach = Vec2::splat(self.solid_reach());
        self.tiles_touching(
            Vec2::new(min.x, min.z) - reach,
            Vec2::new(max.x, max.z) + reach,
            out,
        );
    }

    /// Calcule les sols superposés d'une tuile et les cellules du sol naturel qu'un solide
    /// rend impraticables. Lecture seule : les tuiles se calculent en parallèle.
    pub(crate) fn scan_levels(&self, t: usize) -> (Option<Box<LevelTile>>, Vec<usize>) {
        let Some(keys) = self.solid_index.get(&(t as u32)) else {
            return (None, Vec::new());
        };
        let solids: Vec<Prepared> = keys
            .iter()
            .filter_map(|k| self.solids.get(k))
            .map(|s| Prepared::new(*s))
            .collect();
        let inflate = self.inflate();
        let (x0, z0, x1, z1) = self.tile_bounds(t);
        let obstacles = self.obstacles_near((x0, z0, x1, z1));
        let reach = self.solid_reach();
        let (step, tall) = (self.config.max_step, self.config.agent_height);
        let min_cos = self.config.max_slope_degrees.to_radians().cos() - 1e-4;
        let foot = (self.config.agent_radius * 0.5).min(0.25);
        let mut tile = LevelTile {
            x0,
            z0,
            width: x1 - x0,
            start: vec![0],
            ..LevelTile::default()
        };
        let mut blocked = Vec::new();
        let mut hits: Vec<Hit> = Vec::new();
        let mut tops: Vec<f32> = Vec::new();
        for z in z0..z1 {
            for x in x0..x1 {
                let c = self.cell_center(x, z);
                gather(&solids, c, reach, &mut hits);
                if !hits.is_empty() {
                    // Debout à la hauteur `h` : rien dans le corps, aucun mur dans le rayon. Un
                    // solide voisin peut monter d'une marche, puis comme un escalier raide.
                    let stands = |h: f32| {
                        !hits.iter().any(|s| {
                            s.low < h + tall
                                && if s.covers {
                                    s.high > h + SAME_FLOOR
                                } else {
                                    s.high > h + step + s.distance
                                }
                        })
                    };
                    let ground = self.ground.height(c.x, c.y);
                    let cell = z * self.width + x;
                    let on_ground = self.ground_ok[cell];
                    if on_ground && !stands(ground) {
                        blocked.push(cell);
                    }
                    tops.clear();
                    tops.extend(
                        hits.iter()
                            .filter(|s| s.covers && s.cos >= min_cos)
                            .map(|s| s.high),
                    );
                    tops.sort_by(f32::total_cmp);
                    tops.dedup_by(|a, b| (*a - *b).abs() <= SAME_FLOOR);
                    for &h in &tops {
                        // Au ras du sol naturel : c'est lui ; enterré : personne n'y tient.
                        let buried = on_ground && h - ground <= SAME_FLOOR && ground - h < tall;
                        if buried || !stands(h) {
                            continue;
                        }
                        let supported = foot <= 0.0
                            || [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y].iter().all(|d| {
                                let q = c + *d * foot;
                                let floor = h - step - foot;
                                let g = self.ground.height(q.x, q.y);
                                (g >= floor && g <= h + step)
                                    || solids.iter().any(|s| {
                                        s.column(q)
                                            .is_some_and(|(_, hi, _)| hi >= floor && hi <= h + tall)
                                    })
                            });
                        let free = !obstacles
                            .iter()
                            .any(|o| o.blocks_height(h, tall, step) && o.contains(c, inflate));
                        if supported && free {
                            tile.heights.push(h);
                        }
                    }
                }
                tile.start.push(tile.heights.len() as u32);
            }
        }
        if tile.heights.is_empty() {
            return (None, blocked);
        }
        let n = self.column_count();
        let max_slots = (u32::MAX >> LOCAL_BITS) / n;
        tile.build_regions(self.step_limit(), |i| {
            let slot = (i >> LOCAL_BITS) as u32 + 1;
            (slot < max_slots).then(|| {
                ((t as u32 + n * slot) << LOCAL_BITS) | (i as u32 & ((1 << LOCAL_BITS) - 1))
            })
        });
        (Some(Box::new(tile)), blocked)
    }

    /// Rectangle d'une région d'étage.
    pub(crate) fn level_rect(&self, poly: PolyId) -> Option<CellRect> {
        let n = self.column_count();
        let (column, slot) = (poly.tile() % n, poly.tile() / n);
        let local = (poly.0 & ((1 << LOCAL_BITS) - 1)) as usize;
        let i = ((slot as usize - 1) << LOCAL_BITS) + local;
        self.levels
            .get(column as usize)?
            .as_deref()?
            .rects
            .get(i)
            .copied()
    }

    /// Régions des étages.
    pub(crate) fn level_polys(&self) -> impl Iterator<Item = PolyId> + '_ {
        let n = self.column_count();
        self.levels.iter().enumerate().flat_map(move |(t, tile)| {
            let count = tile.as_deref().map_or(0, |l| l.rects.len());
            (0..count).map(move |i| {
                let slot = (i >> LOCAL_BITS) as u32 + 1;
                PolyId(((t as u32 + n * slot) << LOCAL_BITS) | (i as u32 & ((1 << LOCAL_BITS) - 1)))
            })
        })
    }

    /// `true` si la région est sur un solide (et non sur le sol naturel).
    #[must_use]
    pub fn is_level(&self, poly: PolyId) -> bool {
        poly.tile() >= self.column_count()
    }

    /// Hauteur du sol de la région `poly` dans la cellule `(x, z)`.
    fn poly_cell_height(&self, poly: PolyId, x: usize, z: usize) -> Option<f32> {
        if !self.is_level(poly) {
            return Some(self.cell_ground(x, z));
        }
        let tile = self.level_tile_of(x, z)?;
        tile.column(x, z)
            .find(|i| tile.regions[*i] == poly.0)
            .map(|i| tile.heights[i])
    }

    /// Hauteur du sol de la région `poly` au plus près de `p`.
    #[must_use]
    pub fn poly_height(&self, poly: PolyId, p: Vec2) -> f32 {
        let Some(r) = self.rect(poly) else {
            return self.height(p);
        };
        let f = ((p - self.origin) / self.config.cell_size).max(Vec2::ZERO);
        let x = (f.x as usize).clamp(r.x0 as usize, r.x1 as usize - 1);
        let z = (f.y as usize).clamp(r.z0 as usize, r.z1 as usize - 1);
        self.poly_cell_height(poly, x, z)
            .unwrap_or_else(|| self.height(p))
    }

    /// Région atteinte en entrant dans la cellule `(x, z)` depuis un sol de hauteur `y`.
    fn region_near(&self, x: usize, z: usize, y: f32) -> u32 {
        let limit = self.step_limit();
        let ground = self.region[z * self.width + x];
        let Some(tile) = self.level_tile_of(x, z) else {
            return if ground != NONE && (self.cell_ground(x, z) - y).abs() <= limit {
                ground
            } else {
                NONE
            };
        };
        if ground != NONE && (self.cell_ground(x, z) - y).abs() <= limit {
            return ground;
        }
        tile.nearest(x, z, y, limit)
            .map_or(NONE, |i| tile.regions[i])
    }

    /// Portails d'une région quand la carte a des étages.
    pub(crate) fn for_each_level_portal(
        &self,
        poly: PolyId,
        r: CellRect,
        f: &mut dyn FnMut(PolyId, Vec2, Vec2),
    ) {
        let (cs, o) = (self.config.cell_size, self.origin);
        let natural = !self.is_level(poly);
        let (x0, z0, x1, z1) = (r.x0 as usize, r.z0 as usize, r.x1 as usize, r.z1 as usize);
        // Région voisine vue depuis la cellule de bord `(x, z)` vers `(nx, nz)`.
        let look = |x: usize, z: usize, nx: usize, nz: usize| -> u32 {
            if natural {
                // Entre deux cellules du sol naturel : toujours reliées (pente déjà vérifiée).
                let id = self.region[nz * self.width + nx];
                if id != NONE || self.level_tile_of(nx, nz).is_none() {
                    return id;
                }
            }
            self.poly_cell_height(poly, x, z)
                .map_or(NONE, |y| self.region_near(nx, nz, y))
        };
        let mut side = |from: usize,
                        to: usize,
                        id_at: &dyn Fn(usize) -> u32,
                        point: &dyn Fn(usize) -> Vec2| {
            let mut i = from;
            while i < to {
                let id = id_at(i);
                let start = i;
                i += 1;
                while i < to && id_at(i) == id {
                    i += 1;
                }
                if id != NONE {
                    f(PolyId(id), point(start), point(i));
                }
            }
        };
        if x0 > 0 {
            let edge = o.x + x0 as f32 * cs;
            side(z0, z1, &|z| look(x0, z, x0 - 1, z), &|z| {
                Vec2::new(edge, o.y + z as f32 * cs)
            });
        }
        if x1 < self.width {
            let edge = o.x + x1 as f32 * cs;
            side(z0, z1, &|z| look(x1 - 1, z, x1, z), &|z| {
                Vec2::new(edge, o.y + z as f32 * cs)
            });
        }
        if z0 > 0 {
            let edge = o.y + z0 as f32 * cs;
            side(x0, x1, &|x| look(x, z0, x, z0 - 1), &|x| {
                Vec2::new(o.x + x as f32 * cs, edge)
            });
        }
        if z1 < self.depth {
            let edge = o.y + z1 as f32 * cs;
            side(x0, x1, &|x| look(x, z1 - 1, x, z1), &|x| {
                Vec2::new(o.x + x as f32 * cs, edge)
            });
        }
    }

    /// Sols marchables de la cellule `(x, z)`, du plus proche de `y` au plus éloigné exclu :
    /// appelle `f` pour chacun.
    fn for_each_spot(&self, x: usize, z: usize, mut f: impl FnMut(Spot)) {
        let ground = self.region[z * self.width + x];
        if ground != NONE {
            f(Spot {
                height: self.cell_ground(x, z),
                region: ground,
                rank: 0,
            });
        }
        if let Some(tile) = self.level_tile_of(x, z) {
            let column = tile.column(x, z);
            for i in column.clone() {
                if tile.regions[i] != NONE {
                    f(Spot {
                        height: tile.heights[i],
                        region: tile.regions[i],
                        rank: (i - column.start) as u32 + 1,
                    });
                }
            }
        }
    }

    fn spot_near(&self, x: usize, z: usize, y: f32, limit: f32) -> Option<Spot> {
        let mut best: Option<Spot> = None;
        self.for_each_spot(x, z, |s| {
            let d = (s.height - y).abs();
            if d <= limit && best.is_none_or(|b| d < (b.height - y).abs()) {
                best = Some(s);
            }
        });
        best
    }

    /// Sols marchables à la verticale de `p`, du plus bas au plus haut.
    #[must_use]
    pub fn floors(&self, p: Vec2) -> Vec<f32> {
        let mut out = Vec::new();
        if let Some((x, z)) = self.cell_of(p) {
            self.for_each_spot(x, z, |s| out.push(s.height));
        }
        out.sort_by(f32::total_cmp);
        out
    }

    /// Hauteur lissée du sol en `p` autour du sol de hauteur `y` : interpolée entre les
    /// cellules voisines reliées (un escalier se monte sans à-coups).
    #[must_use]
    pub fn smooth_height(&self, p: Vec2, y: f32) -> f32 {
        let f = (p - self.origin) / self.config.cell_size - 0.5;
        let base = f.floor();
        let t = f - base;
        let limit = self.step_limit() * 1.5;
        let at = |dx: i32, dz: i32| -> f32 {
            let (x, z) = (base.x as i32 + dx, base.y as i32 + dz);
            if x < 0 || z < 0 || x as usize >= self.width || z as usize >= self.depth {
                return y;
            }
            self.spot_near(x as usize, z as usize, y, limit)
                .map_or(y, |s| s.height)
        };
        let a = at(0, 0) * (1.0 - t.x) + at(1, 0) * t.x;
        let b = at(0, 1) * (1.0 - t.x) + at(1, 1) * t.x;
        a * (1.0 - t.y) + b * t.y
    }

    /// Déplacement à pied jusqu'en `to` depuis un sol de hauteur `y` : nouvelle hauteur, ou
    /// `None` si `to` n'est pas marchable à cet étage (mur, vide, autre étage).
    #[must_use]
    pub fn walk(&self, y: f32, to: Vec2) -> Option<f32> {
        let (x, z) = self.cell_of(to)?;
        let spot = self.spot_near(x, z, y, self.step_limit() + 0.05)?;
        Some(if spot.rank == 0 {
            self.height(to)
        } else {
            self.smooth_height(to, spot.height)
        })
    }

    /// Le segment `a → b` se parcourt à pied en partant de la hauteur `y`.
    #[must_use]
    pub fn walkable_from(&self, a: Vec2, y: f32, b: Vec2) -> bool {
        let steps = (a.distance(b) / (self.config.cell_size * 0.25))
            .ceil()
            .max(1.0) as usize;
        let mut y = y;
        (0..=steps).all(|i| match self.walk(y, a.lerp(b, i as f32 / steps as f32)) {
            Some(h) => {
                y = h;
                true
            }
            None => false,
        })
    }

    /// Pose un point du monde sur le navmesh, à l'étage le plus proche de sa hauteur (un
    /// mètre d'écart vertical compte comme deux mètres à plat), à moins de `radius` mètres.
    #[must_use]
    pub fn locate(&self, p: Vec3, radius: f32) -> Option<NavPoint> {
        let q = Vec2::new(p.x, p.z);
        let cs = self.config.cell_size;
        let f = ((q - self.origin) / cs).floor();
        if !f.is_finite() {
            return None;
        }
        let (cx, cz) = (f.x as i64, f.y as i64);
        let mut best: Option<(f32, NavPoint)> = None;
        let rings = (radius / cs).ceil().max(0.0) as i64;
        for ring in 0..=rings {
            if best.is_some_and(|(d, _)| d <= (ring as f32 - 1.0) * cs) {
                break;
            }
            for dz in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs() != ring && dz.abs() != ring {
                        continue;
                    }
                    let (x, z) = (cx + dx, cz + dz);
                    if x < 0 || z < 0 || x as usize >= self.width || z as usize >= self.depth {
                        continue;
                    }
                    let (x, z) = (x as usize, z as usize);
                    let at = if ring == 0 { q } else { self.cell_center(x, z) };
                    let flat = at.distance(q);
                    self.for_each_spot(x, z, |s| {
                        let d = flat + 2.0 * (s.height - p.y).abs();
                        if best.is_none_or(|(b, _)| d < b) {
                            best = Some((
                                d,
                                NavPoint {
                                    position: at,
                                    height: s.height,
                                    poly: PolyId(s.region),
                                    rank: s.rank,
                                },
                            ));
                        }
                    });
                }
            }
        }
        best.map(|(_, mut point)| {
            point.height = if point.rank == 0 {
                self.height(point.position)
            } else {
                self.smooth_height(point.position, point.height)
            };
            point
        })
    }
}

fn gather(solids: &[Prepared], c: Vec2, reach: f32, hits: &mut Vec<Hit>) {
    hits.clear();
    for s in solids {
        if c.x + reach < s.min.x
            || c.x - reach > s.max.x
            || c.y + reach < s.min.z
            || c.y - reach > s.max.z
        {
            continue;
        }
        if let Some(yaw) = s.upright {
            let distance = s.distance(c, yaw);
            if distance < reach {
                hits.push(Hit {
                    distance,
                    low: s.min.y,
                    high: s.max.y,
                    cos: 1.0,
                    covers: distance <= 0.0,
                });
            }
            continue;
        }
        if let Some((low, high, cos)) = s.column(c) {
            hits.push(Hit {
                distance: 0.0,
                low,
                high,
                cos,
                covers: true,
            });
        }
        for k in 0..8 {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            if let Some((low, high, cos)) = s.column(c + Vec2::new(a.cos(), a.sin()) * reach) {
                hits.push(Hit {
                    distance: reach,
                    low,
                    high,
                    cos,
                    covers: false,
                });
            }
        }
    }
}
