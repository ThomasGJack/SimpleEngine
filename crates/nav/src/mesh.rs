//! NavMesh automatique et dynamique.
//!
//! Construction : le sol ([`Ground`]) est découpé en cellules (voxels 2D) ; une cellule est
//! marchable si le sol n'y est ni interdit ni trop pentu et qu'aucun obstacle (agrandi du
//! rayon des agents) ne la couvre. Chaque tuile de cellules est ensuite pavée de rectangles
//! maximaux (régions convexes) ; deux régions qui se touchent sont reliées par un portail.
//! Les chemins : A* sur les régions puis « string pulling » (algorithme de l'entonnoir).
//!
//! Dynamique : ajouter, déplacer ou retirer un obstacle ne reconstruit que les tuiles qu'il
//! touche ; la version du navmesh change et les tuiles modifiées sont signalées pour que
//! les chemins qui les traversent soient recalculés.

use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::sync::Arc;

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::hier::{Corridor, CorridorCache, PathCacheStats};
use crate::{Footprint, Ground, NavError, Rng};

/// Aucune région (cellule non marchable).
const NONE: u32 = u32::MAX;
/// Bits réservés au numéro de région dans une tuile (`tile_cells² ≤ 2048`).
const LOCAL_BITS: u32 = 11;
/// Plafond d'expansions d'A* (évite les recherches sans fin sur une carte immense).
const MAX_EXPANSIONS: usize = 200_000;

/// Paramètres de construction du navmesh.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavConfig {
    /// Taille d'une cellule (m). Plus petit = plus précis, plus lent.
    pub cell_size: f32,
    /// Côté d'une tuile en cellules (unité de reconstruction locale), 4 à 45.
    pub tile_cells: u32,
    /// Rayon des agents (m) : les obstacles sont agrandis d'autant.
    pub agent_radius: f32,
    /// Pente maximale marchable (degrés).
    pub max_slope_degrees: f32,
    /// Coin minimal `(x, z)` de la zone couverte.
    pub min: [f32; 2],
    /// Coin maximal `(x, z)` de la zone couverte.
    pub max: [f32; 2],
    /// Facteur de grossissement de la grille des flow fields (1 = cellules du navmesh).
    pub flow_factor: u32,
}

impl Default for NavConfig {
    fn default() -> Self {
        Self {
            cell_size: 0.5,
            tile_cells: 32,
            agent_radius: 0.4,
            max_slope_degrees: 35.0,
            min: [-50.0, -50.0],
            max: [50.0, 50.0],
            flow_factor: 2,
        }
    }
}

impl NavConfig {
    fn validate(&self) -> Result<(usize, usize), NavError> {
        let bad = |m: String| Err(NavError::InvalidConfig(m));
        if !(self.cell_size > 0.01 && self.cell_size <= 10.0) {
            return bad(format!(
                "cell_size = {} (attendu entre 0,01 et 10 m)",
                self.cell_size
            ));
        }
        if !(4..=45).contains(&self.tile_cells) {
            return bad(format!(
                "tile_cells = {} (attendu entre 4 et 45)",
                self.tile_cells
            ));
        }
        if !(1..=8).contains(&self.flow_factor) {
            return bad(format!(
                "flow_factor = {} (attendu entre 1 et 8)",
                self.flow_factor
            ));
        }
        if !(self.agent_radius >= 0.0 && self.agent_radius < 50.0) {
            return bad(format!("agent_radius = {} invalide", self.agent_radius));
        }
        let size = Vec2::from(self.max) - Vec2::from(self.min);
        if !(size.x > 0.0 && size.y > 0.0) {
            return bad(format!(
                "zone vide : min = {:?}, max = {:?} (max doit dépasser min)",
                self.min, self.max
            ));
        }
        let w = (size.x / self.cell_size).ceil() as usize;
        let d = (size.y / self.cell_size).ceil() as usize;
        if w.saturating_mul(d) > 16_000_000 {
            return bad(format!(
                "{w} × {d} cellules : trop (16 millions maximum) ; augmentez cell_size ou réduisez la zone"
            ));
        }
        Ok((w, d))
    }
}

/// Rectangle de cellules `[x0, x1) × [z0, z1)` : une région convexe du navmesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    /// Première colonne.
    pub x0: u32,
    /// Première ligne.
    pub z0: u32,
    /// Colonne de fin (exclue).
    pub x1: u32,
    /// Ligne de fin (exclue).
    pub z1: u32,
}

/// Identifiant d'une région : `tuile << 11 | numéro local`. Change quand sa tuile est
/// reconstruite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PolyId(pub u32);

impl PolyId {
    /// Tuile de la région.
    #[must_use]
    pub fn tile(self) -> u32 {
        self.0 >> LOCAL_BITS
    }
}

/// Chemin calculé : points de passage (plan XZ) et régions traversées.
#[derive(Debug, Clone, PartialEq)]
pub struct NavRoute {
    /// Départ (recalé sur le navmesh), coins, arrivée.
    pub points: Vec<Vec2>,
    /// Régions traversées, dans l'ordre.
    pub polys: Vec<PolyId>,
}

impl NavRoute {
    /// Longueur totale (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.points.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// Tuiles traversées (triées, sans doublon).
    #[must_use]
    pub fn tiles(&self) -> Vec<u32> {
        let set: BTreeSet<u32> = self.polys.iter().map(|p| p.tile()).collect();
        set.into_iter().collect()
    }
}

/// Statistiques de construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct NavStats {
    /// Cellules de la grille.
    pub cells: usize,
    /// Cellules marchables.
    pub walkable_cells: usize,
    /// Régions convexes.
    pub regions: usize,
    /// Tuiles.
    pub tiles: usize,
    /// Obstacles connus.
    pub obstacles: usize,
    /// Tuiles reconstruites depuis la construction initiale.
    pub tiles_rebuilt: u64,
}

/// Le navmesh : grille marchable, régions, portails, obstacles dynamiques.
pub struct NavMesh {
    config: NavConfig,
    origin: Vec2,
    width: usize,
    depth: usize,
    tiles_x: usize,
    tiles_z: usize,
    ground: Arc<dyn Ground>,
    ground_ok: Vec<bool>,
    walkable: Vec<bool>,
    region: Vec<u32>,
    tiles: Vec<Vec<CellRect>>,
    obstacles: BTreeMap<u64, Footprint>,
    version: u64,
    tiles_rebuilt: u64,
    /// Phase 102 : corridors partagés et hiérarchie (caches, recalculables).
    paths: CorridorCache,
}

impl std::fmt::Debug for NavMesh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavMesh")
            .field("config", &self.config)
            .field("stats", &self.stats())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
struct Node {
    g: f32,
    parent: Option<PolyId>,
    entry: Vec2,
    portal: (Vec2, Vec2),
    closed: bool,
}

impl NavMesh {
    /// Construit le navmesh de la zone `config.min..config.max` à partir du sol et des
    /// obstacles (clé stable, ex. l'`EntityId`, et empreinte).
    ///
    /// # Errors
    /// [`NavError::InvalidConfig`] (taille de cellule, zone vide, grille trop grande…).
    pub fn build(
        config: NavConfig,
        ground: Arc<dyn Ground>,
        obstacles: impl IntoIterator<Item = (u64, Footprint)>,
    ) -> Result<Self, NavError> {
        let (width, depth) = config.validate()?;
        let tc = config.tile_cells as usize;
        let origin = Vec2::from(config.min);
        let mut ground_ok = vec![false; width * depth];
        for z in 0..depth {
            for x in 0..width {
                let c = origin + (Vec2::new(x as f32, z as f32) + 0.5) * config.cell_size;
                ground_ok[z * width + x] = !ground.is_blocked(c.x, c.y)
                    && ground.slope_degrees(c.x, c.y) <= config.max_slope_degrees;
            }
        }
        let mut mesh = Self {
            config,
            origin,
            width,
            depth,
            tiles_x: width.div_ceil(tc),
            tiles_z: depth.div_ceil(tc),
            ground,
            walkable: ground_ok.clone(),
            ground_ok,
            region: vec![NONE; width * depth],
            tiles: Vec::new(),
            obstacles: obstacles.into_iter().collect(),
            version: 1,
            tiles_rebuilt: 0,
            paths: CorridorCache::default(),
        };
        mesh.tiles = vec![Vec::new(); mesh.tiles_x * mesh.tiles_z];
        let all: Vec<Footprint> = mesh.obstacles.values().copied().collect();
        for footprint in &all {
            mesh.rasterize(footprint, (0, 0, width, depth));
        }
        for t in 0..mesh.tiles.len() {
            mesh.build_regions(t);
        }
        Ok(mesh)
    }

    /// Paramètres de construction.
    #[must_use]
    pub fn config(&self) -> &NavConfig {
        &self.config
    }

    /// Sol utilisé.
    #[must_use]
    pub fn ground(&self) -> &Arc<dyn Ground> {
        &self.ground
    }

    /// Version : augmente à chaque reconstruction de tuiles.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Taille de la grille en cellules `(largeur X, profondeur Z)`.
    #[must_use]
    pub fn grid_size(&self) -> (usize, usize) {
        (self.width, self.depth)
    }

    /// Coin `(x, z)` de la cellule `[0, 0]`.
    #[must_use]
    pub fn origin(&self) -> Vec2 {
        self.origin
    }

    /// Obstacles connus, par clé.
    #[must_use]
    pub fn obstacles(&self) -> &BTreeMap<u64, Footprint> {
        &self.obstacles
    }

    /// Statistiques.
    #[must_use]
    pub fn stats(&self) -> NavStats {
        NavStats {
            cells: self.width * self.depth,
            walkable_cells: self.walkable.iter().filter(|w| **w).count(),
            regions: self.tiles.iter().map(Vec::len).sum(),
            tiles: self.tiles.len(),
            obstacles: self.obstacles.len(),
            tiles_rebuilt: self.tiles_rebuilt,
        }
    }

    /// Distance d'agrandissement des obstacles : rayon de l'agent + demi-diagonale de
    /// cellule (garantit qu'un agent dans une cellule marchable n'entre jamais dans
    /// l'empreinte d'un obstacle).
    fn inflate(&self) -> f32 {
        self.config.agent_radius + self.config.cell_size * std::f32::consts::FRAC_1_SQRT_2
    }

    fn cell_center(&self, x: usize, z: usize) -> Vec2 {
        self.origin + (Vec2::new(x as f32, z as f32) + 0.5) * self.config.cell_size
    }

    /// Cellule contenant `p`, si `p` est dans la zone.
    #[must_use]
    pub fn cell_of(&self, p: Vec2) -> Option<(usize, usize)> {
        let f = (p - self.origin) / self.config.cell_size;
        if f.x < 0.0 || f.y < 0.0 || !f.is_finite() {
            return None;
        }
        let (x, z) = (f.x as usize, f.y as usize);
        (x < self.width && z < self.depth).then_some((x, z))
    }

    /// `true` si la cellule `(x, z)` est marchable.
    #[must_use]
    pub fn cell_walkable(&self, x: usize, z: usize) -> bool {
        x < self.width && z < self.depth && self.walkable[z * self.width + x]
    }

    /// `true` si le point est sur une zone marchable.
    #[must_use]
    pub fn is_walkable(&self, p: Vec2) -> bool {
        self.cell_of(p)
            .is_some_and(|(x, z)| self.walkable[z * self.width + x])
    }

    /// Région contenant `p`.
    #[must_use]
    pub fn poly_at(&self, p: Vec2) -> Option<PolyId> {
        let (x, z) = self.cell_of(p)?;
        let r = self.region[z * self.width + x];
        (r != NONE).then_some(PolyId(r))
    }

    /// Rectangle de cellules d'une région (`None` si elle n'existe plus).
    #[must_use]
    pub fn rect(&self, poly: PolyId) -> Option<CellRect> {
        let local = (poly.0 & ((1 << LOCAL_BITS) - 1)) as usize;
        self.tiles.get(poly.tile() as usize)?.get(local).copied()
    }

    /// Rectangle d'une région en mètres `(min, max)`.
    #[must_use]
    pub fn rect_world(&self, poly: PolyId) -> Option<(Vec2, Vec2)> {
        let r = self.rect(poly)?;
        let cs = self.config.cell_size;
        Some((
            self.origin + Vec2::new(r.x0 as f32, r.z0 as f32) * cs,
            self.origin + Vec2::new(r.x1 as f32, r.z1 as f32) * cs,
        ))
    }

    /// Toutes les régions (pour l'affichage de débogage).
    pub fn polys(&self) -> impl Iterator<Item = PolyId> + '_ {
        self.tiles.iter().enumerate().flat_map(|(t, rects)| {
            (0..rects.len()).map(move |i| PolyId(((t as u32) << LOCAL_BITS) | i as u32))
        })
    }

    /// Hauteur du sol en `p`.
    #[must_use]
    pub fn height(&self, p: Vec2) -> f32 {
        self.ground.height(p.x, p.y)
    }

    fn tile_bounds(&self, t: usize) -> (usize, usize, usize, usize) {
        let tc = self.config.tile_cells as usize;
        let (tx, tz) = (t % self.tiles_x, t / self.tiles_x);
        (
            tx * tc,
            tz * tc,
            ((tx + 1) * tc).min(self.width),
            ((tz + 1) * tc).min(self.depth),
        )
    }

    /// Marque non marchables les cellules de `bounds` couvertes par l'empreinte agrandie.
    fn rasterize(&mut self, footprint: &Footprint, bounds: (usize, usize, usize, usize)) {
        let inflate = self.inflate();
        let (min, max) = footprint.aabb(inflate);
        let cs = self.config.cell_size;
        let lo = ((min - self.origin) / cs).floor();
        let hi = ((max - self.origin) / cs).ceil();
        let x0 = (lo.x.max(0.0) as usize).max(bounds.0);
        let z0 = (lo.y.max(0.0) as usize).max(bounds.1);
        let x1 = (hi.x.max(0.0) as usize).min(bounds.2);
        let z1 = (hi.y.max(0.0) as usize).min(bounds.3);
        for z in z0..z1 {
            for x in x0..x1 {
                if footprint.contains(self.cell_center(x, z), inflate) {
                    self.walkable[z * self.width + x] = false;
                }
            }
        }
    }

    /// Pave la tuile `t` de rectangles maximaux (gloutons, ordre de balayage fixe).
    fn build_regions(&mut self, t: usize) {
        let (bx0, bz0, bx1, bz1) = self.tile_bounds(t);
        let w = self.width;
        for z in bz0..bz1 {
            self.region[z * w + bx0..z * w + bx1].fill(NONE);
        }
        let mut rects = Vec::new();
        let free =
            |m: &Self, x: usize, z: usize| m.walkable[z * w + x] && m.region[z * w + x] == NONE;
        for z in bz0..bz1 {
            for x in bx0..bx1 {
                if !free(self, x, z) {
                    continue;
                }
                let mut x1 = x + 1;
                while x1 < bx1 && free(self, x1, z) {
                    x1 += 1;
                }
                let mut z1 = z + 1;
                while z1 < bz1 && (x..x1).all(|xx| free(self, xx, z1)) {
                    z1 += 1;
                }
                let id = ((t as u32) << LOCAL_BITS) | rects.len() as u32;
                for zz in z..z1 {
                    self.region[zz * w + x..zz * w + x1].fill(id);
                }
                rects.push(CellRect {
                    x0: x as u32,
                    z0: z as u32,
                    x1: x1 as u32,
                    z1: z1 as u32,
                });
            }
        }
        self.tiles[t] = rects;
    }

    fn tiles_touching(&self, min: Vec2, max: Vec2, out: &mut BTreeSet<u32>) {
        let size = self.config.tile_cells as f32 * self.config.cell_size;
        let lo = ((min - self.origin) / size).floor();
        let hi = ((max - self.origin) / size).floor();
        if hi.x < 0.0 || hi.y < 0.0 || lo.x >= self.tiles_x as f32 || lo.y >= self.tiles_z as f32 {
            return;
        }
        let (x0, z0) = (lo.x.max(0.0) as usize, lo.y.max(0.0) as usize);
        let x1 = (hi.x as usize).min(self.tiles_x - 1);
        let z1 = (hi.y as usize).min(self.tiles_z - 1);
        for tz in z0..=z1 {
            for tx in x0..=x1 {
                out.insert((tz * self.tiles_x + tx) as u32);
            }
        }
    }

    /// Ajoute, déplace (`Some`) ou retire (`None`) des obstacles, puis reconstruit uniquement
    /// les tuiles touchées. Renvoie ces tuiles (vide si rien n'a changé).
    pub fn update_obstacles(
        &mut self,
        changes: impl IntoIterator<Item = (u64, Option<Footprint>)>,
    ) -> BTreeSet<u32> {
        let inflate = self.inflate();
        let mut dirty = BTreeSet::new();
        for (key, footprint) in changes {
            let old = match footprint {
                Some(f) => {
                    if self.obstacles.get(&key) == Some(&f) {
                        continue;
                    }
                    let (min, max) = f.aabb(inflate);
                    self.tiles_touching(min, max, &mut dirty);
                    self.obstacles.insert(key, f)
                }
                None => self.obstacles.remove(&key),
            };
            if let Some(old) = old {
                let (min, max) = old.aabb(inflate);
                self.tiles_touching(min, max, &mut dirty);
            }
        }
        if !dirty.is_empty() {
            self.rebuild_tiles(&dirty);
        }
        dirty
    }

    /// Le sol a changé dans le rectangle `min..max` (terrain sculpté) : relit le sol et
    /// reconstruit les tuiles concernées. Renvoie ces tuiles.
    pub fn refresh_ground(&mut self, min: Vec2, max: Vec2) -> BTreeSet<u32> {
        let mut dirty = BTreeSet::new();
        self.tiles_touching(min, max, &mut dirty);
        for &t in &dirty {
            let (x0, z0, x1, z1) = self.tile_bounds(t as usize);
            for z in z0..z1 {
                for x in x0..x1 {
                    let c = self.cell_center(x, z);
                    self.ground_ok[z * self.width + x] = !self.ground.is_blocked(c.x, c.y)
                        && self.ground.slope_degrees(c.x, c.y) <= self.config.max_slope_degrees;
                }
            }
        }
        self.rebuild_tiles(&dirty);
        dirty
    }

    fn rebuild_tiles(&mut self, dirty: &BTreeSet<u32>) {
        let inflate = self.inflate();
        let size = self.config.tile_cells as f32 * self.config.cell_size;
        for &t in dirty {
            let t = t as usize;
            let bounds = self.tile_bounds(t);
            let (x0, z0, x1, z1) = bounds;
            for z in z0..z1 {
                let row = z * self.width;
                self.walkable[row + x0..row + x1]
                    .copy_from_slice(&self.ground_ok[row + x0..row + x1]);
            }
            let tmin = self.origin + Vec2::new(x0 as f32, z0 as f32) * self.config.cell_size;
            let tmax = tmin + Vec2::splat(size);
            let hits: Vec<Footprint> = self
                .obstacles
                .values()
                .filter(|f| {
                    let (a, b) = f.aabb(inflate);
                    a.x <= tmax.x && b.x >= tmin.x && a.y <= tmax.y && b.y >= tmin.y
                })
                .copied()
                .collect();
            for f in &hits {
                self.rasterize(f, bounds);
            }
            self.build_regions(t);
            self.tiles_rebuilt += 1;
        }
        self.version += 1;
        self.paths.invalidate();
    }

    /// Appelle `f(voisine, a, b)` pour chaque portail de la région : segment `[a, b]`
    /// partagé avec une région voisine (y compris dans une autre tuile).
    pub fn for_each_portal(&self, poly: PolyId, mut f: impl FnMut(PolyId, Vec2, Vec2)) {
        let Some(r) = self.rect(poly) else {
            return;
        };
        let (w, cs, o) = (self.width, self.config.cell_size, self.origin);
        let (x0, z0, x1, z1) = (r.x0 as usize, r.z0 as usize, r.x1 as usize, r.z1 as usize);
        // Côtés verticaux (X fixe) : balayage le long de Z.
        let scan_z = |x: usize, edge_x: f32, f: &mut dyn FnMut(PolyId, Vec2, Vec2)| {
            let mut z = z0;
            while z < z1 {
                let id = self.region[z * w + x];
                let start = z;
                while z < z1 && self.region[z * w + x] == id {
                    z += 1;
                }
                if id != NONE {
                    f(
                        PolyId(id),
                        Vec2::new(edge_x, o.y + start as f32 * cs),
                        Vec2::new(edge_x, o.y + z as f32 * cs),
                    );
                }
            }
        };
        if x0 > 0 {
            scan_z(x0 - 1, o.x + x0 as f32 * cs, &mut f);
        }
        if x1 < w {
            scan_z(x1, o.x + x1 as f32 * cs, &mut f);
        }
        let scan_x = |z: usize, edge_z: f32, f: &mut dyn FnMut(PolyId, Vec2, Vec2)| {
            let mut x = x0;
            while x < x1 {
                let id = self.region[z * w + x];
                let start = x;
                while x < x1 && self.region[z * w + x] == id {
                    x += 1;
                }
                if id != NONE {
                    f(
                        PolyId(id),
                        Vec2::new(o.x + start as f32 * cs, edge_z),
                        Vec2::new(o.x + x as f32 * cs, edge_z),
                    );
                }
            }
        };
        if z0 > 0 {
            scan_x(z0 - 1, o.y + z0 as f32 * cs, &mut f);
        }
        if z1 < self.depth {
            scan_x(z1, o.y + z1 as f32 * cs, &mut f);
        }
    }

    /// `true` si le segment `a → b` reste sur des cellules marchables (échantillonné tous
    /// les quarts de cellule).
    #[must_use]
    pub fn segment_walkable(&self, a: Vec2, b: Vec2) -> bool {
        let steps = (a.distance(b) / (self.config.cell_size * 0.25))
            .ceil()
            .max(1.0) as usize;
        (0..=steps).all(|i| self.is_walkable(a.lerp(b, i as f32 / steps as f32)))
    }

    /// Point marchable le plus proche de `p` (lui-même s'il l'est), à moins de `max_radius`.
    #[must_use]
    pub fn nearest_walkable(&self, p: Vec2, max_radius: f32) -> Option<Vec2> {
        if self.is_walkable(p) {
            return Some(p);
        }
        let cs = self.config.cell_size;
        let f = ((p - self.origin) / cs).floor();
        let (cx, cz) = (f.x as i64, f.y as i64);
        let rings = (max_radius / cs).ceil() as i64;
        let mut best: Option<(f32, Vec2)> = None;
        for ring in 1..=rings {
            for dz in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs() != ring && dz.abs() != ring {
                        continue;
                    }
                    let (x, z) = (cx + dx, cz + dz);
                    if x < 0 || z < 0 || !self.cell_walkable(x as usize, z as usize) {
                        continue;
                    }
                    let c = self.cell_center(x as usize, z as usize);
                    let d = c.distance_squared(p);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, c));
                    }
                }
            }
            // Un anneau plus loin ne peut pas faire mieux que √2 × l'anneau courant.
            if let Some((d, _)) = best
                && d.sqrt() < (ring as f32 - 1.0) * cs
            {
                break;
            }
        }
        best.filter(|(d, _)| d.sqrt() <= max_radius + cs)
            .map(|(_, c)| c)
    }

    /// Point marchable tiré au hasard dans le disque `(center, radius)` (20 essais).
    pub fn random_point(&self, rng: &mut Rng, center: Vec2, radius: f32) -> Option<Vec2> {
        for _ in 0..20 {
            let a = rng.range(0.0, std::f32::consts::TAU);
            let r = radius * rng.next_f32().sqrt();
            let p = center + Vec2::new(a.cos(), a.sin()) * r;
            if self.is_walkable(p) {
                return Some(p);
            }
        }
        None
    }

    fn out_of_bounds(&self, p: Vec2) -> NavError {
        let max =
            self.origin + Vec2::new(self.width as f32, self.depth as f32) * self.config.cell_size;
        NavError::OutOfBounds {
            x: p.x,
            z: p.y,
            min_x: self.origin.x,
            min_z: self.origin.y,
            max_x: max.x,
            max_z: max.y,
        }
    }

    /// Recale un point sur le navmesh (4 m de recherche autour).
    ///
    /// # Errors
    /// Point hors zone, ou aucune zone marchable proche.
    pub fn snap(&self, p: Vec2) -> Result<Vec2, NavError> {
        if self.cell_of(p).is_none() {
            return Err(self.out_of_bounds(p));
        }
        self.nearest_walkable(p, 4.0).ok_or(NavError::NotWalkable {
            x: p.x,
            z: p.y,
            radius: 4.0,
        })
    }

    /// Taille du cache de corridors partagés (0 = pas de cache).
    pub fn set_path_cache_capacity(&self, capacity: usize) {
        self.paths
            .capacity
            .store(capacity as u64, std::sync::atomic::Ordering::Relaxed);
        if capacity == 0 {
            self.paths.invalidate();
        }
    }

    /// Compteurs du cache de corridors et de la hiérarchie (MCP, bancs).
    #[must_use]
    pub fn path_cache_stats(&self) -> PathCacheStats {
        self.paths.stats()
    }

    fn endpoints(&self, from: Vec2, to: Vec2) -> Result<(Vec2, Vec2, PolyId, PolyId), NavError> {
        let start = self.snap(from)?;
        let goal = self.snap(to)?;
        let (Some(sp), Some(gp)) = (self.poly_at(start), self.poly_at(goal)) else {
            return Err(NavError::NotWalkable {
                x: from.x,
                z: from.y,
                radius: 4.0,
            });
        };
        Ok((start, goal, sp, gp))
    }

    /// Chemin le plus court (approché) de `from` à `to`. Les extrémités sont recalées sur
    /// le navmesh.
    ///
    /// Phase 102 : le corridor (suite de régions) est cherché entre les centres de la
    /// cellule de départ et de celle d'arrivée, par la hiérarchie de grappes (HPA*) pour un
    /// long trajet, puis gardé dans un cache partagé ; seul l'entonnoir est refait avec les
    /// vrais points. Le résultat ne dépend que des deux points et de la version du navmesh.
    ///
    /// # Errors
    /// Point hors zone ou non marchable, ou points non reliés.
    pub fn find_path(&self, from: Vec2, to: Vec2) -> Result<NavRoute, NavError> {
        let (start, goal, sp, gp) = self.endpoints(from, to)?;
        if sp == gp {
            return Ok(NavRoute {
                points: vec![start, goal],
                polys: vec![sp],
            });
        }
        let (Some(sc), Some(gc)) = (self.cell_of(start), self.cell_of(goal)) else {
            return Err(self.out_of_bounds(start));
        };
        let key = (
            (sc.1 * self.width + sc.0) as u32,
            (gc.1 * self.width + gc.0) as u32,
        );
        let corridor = match self.paths.get(key) {
            Some(c) => c,
            None => {
                let (a, b) = (start, goal);
                let c = self.corridor(sp, gp, a, b);
                self.paths.put(key, c.clone());
                c
            }
        };
        match corridor {
            Ok(polys) => {
                let portals = self.corridor_portals(&polys);
                Ok(self.funnel_route(start, goal, polys.to_vec(), portals))
            }
            Err(explored) => Err(NavError::NoPath {
                from_x: from.x,
                from_z: from.y,
                to_x: to.x,
                to_z: to.y,
                explored,
            }),
        }
    }

    /// Chemin sans hiérarchie ni cache : A* complet guidé par les vrais points (référence
    /// des bancs et des tests de qualité).
    ///
    /// # Errors
    /// Comme [`Self::find_path`].
    pub fn find_path_direct(&self, from: Vec2, to: Vec2) -> Result<NavRoute, NavError> {
        let (start, goal, sp, gp) = self.endpoints(from, to)?;
        if sp == gp {
            return Ok(NavRoute {
                points: vec![start, goal],
                polys: vec![sp],
            });
        }
        match self.astar(sp, gp, start, goal, None) {
            Ok((polys, portals)) => Ok(self.funnel_route(start, goal, polys, portals)),
            Err(explored) => Err(NavError::NoPath {
                from_x: from.x,
                from_z: from.y,
                to_x: to.x,
                to_z: to.y,
                explored,
            }),
        }
    }

    /// Corridor de `sp` (point `a`) à `gp` (point `b`) : pur, même entrée, même sortie.
    fn corridor(&self, sp: PolyId, gp: PolyId, a: Vec2, b: Vec2) -> Corridor {
        let tiles_x = self.tiles_x as i64;
        let (ta, tb) = (i64::from(sp.tile()), i64::from(gp.tile()));
        let far = (ta % tiles_x - tb % tiles_x)
            .abs()
            .max((ta / tiles_x - tb / tiles_x).abs())
            >= 2;
        if far {
            let h = self.paths.hierarchy(self);
            if let (Some(ca), Some(cb)) = (h.cluster_of(sp), h.cluster_of(gp)) {
                // Grappes non reliées = régions non reliées : inutile de chercher plus loin.
                let path = h.cluster_path(ca, cb).ok_or(0usize)?;
                self.paths
                    .hierarchical
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mask = h.corridor_mask(&path);
                let allow = |p: PolyId| h.cluster_of(p).is_some_and(|c| mask[c as usize]);
                if let Ok((polys, _)) = self.astar(sp, gp, a, b, Some(&allow)) {
                    return Ok(polys.into());
                }
            }
        }
        self.astar(sp, gp, a, b, None)
            .map(|(polys, _)| polys.into())
    }

    /// Portails entre régions consécutives d'un corridor (le plus long s'il y en a plusieurs).
    fn corridor_portals(&self, polys: &[PolyId]) -> Vec<(Vec2, Vec2)> {
        polys
            .windows(2)
            .map(|w| {
                let mut best: Option<(Vec2, Vec2)> = None;
                self.for_each_portal(w[0], |next, a, b| {
                    if next == w[1] && best.is_none_or(|(p, q)| a.distance(b) > p.distance(q)) {
                        best = Some((a, b));
                    }
                });
                best.unwrap_or_else(|| {
                    let c = (self.poly_center(w[0]) + self.poly_center(w[1])) * 0.5;
                    (c, c)
                })
            })
            .collect()
    }

    /// A* sur les régions (limité à `allow` s'il est donné). Renvoie les régions et les
    /// portails traversés, ou le nombre d'expansions en cas d'échec.
    #[allow(clippy::type_complexity)]
    fn astar(
        &self,
        sp: PolyId,
        gp: PolyId,
        start: Vec2,
        goal: Vec2,
        allow: Option<&dyn Fn(PolyId) -> bool>,
    ) -> Result<(Vec<PolyId>, Vec<(Vec2, Vec2)>), usize> {
        let mut nodes: HashMap<PolyId, Node> = HashMap::new();
        let mut open: BinaryHeap<std::cmp::Reverse<(u32, PolyId)>> = BinaryHeap::new();
        nodes.insert(
            sp,
            Node {
                g: 0.0,
                parent: None,
                entry: start,
                portal: (start, start),
                closed: false,
            },
        );
        open.push(std::cmp::Reverse((start.distance(goal).to_bits(), sp)));
        let mut expansions = 0;
        let mut found = false;
        while let Some(std::cmp::Reverse((_, poly))) = open.pop() {
            let Some(node) = nodes.get_mut(&poly) else {
                continue;
            };
            if node.closed {
                continue;
            }
            node.closed = true;
            let (g, entry) = (node.g, node.entry);
            if poly == gp {
                found = true;
                break;
            }
            expansions += 1;
            if expansions > MAX_EXPANSIONS {
                break;
            }
            self.for_each_portal(poly, |next, a, b| {
                if allow.is_some_and(|ok| !ok(next)) {
                    return;
                }
                let mid = (a + b) * 0.5;
                // Point d'entrée : le point du portail le plus proche de la droite
                // entrée → but, borné au segment (meilleure estimation qu'un milieu).
                let cross = closest_on_segment(a, b, entry, goal).unwrap_or(mid);
                let ng = g + entry.distance(cross);
                let better = nodes.get(&next).is_none_or(|n| !n.closed && ng < n.g);
                if better {
                    nodes.insert(
                        next,
                        Node {
                            g: ng,
                            parent: Some(poly),
                            entry: cross,
                            portal: (a, b),
                            closed: false,
                        },
                    );
                    let f = ng + cross.distance(goal);
                    open.push(std::cmp::Reverse((f.to_bits(), next)));
                }
            });
        }
        if !found {
            return Err(expansions);
        }
        // Corridor : de l'arrivée vers le départ.
        let mut polys = vec![gp];
        let mut portals = Vec::new();
        let mut cur = gp;
        while let Some(node) = nodes.get(&cur) {
            let Some(parent) = node.parent else {
                break;
            };
            portals.push(node.portal);
            polys.push(parent);
            cur = parent;
        }
        polys.reverse();
        portals.reverse();
        Ok((polys, portals))
    }

    /// Entonnoir le long d'un corridor.
    fn funnel_route(
        &self,
        start: Vec2,
        goal: Vec2,
        polys: Vec<PolyId>,
        portals: Vec<(Vec2, Vec2)>,
    ) -> NavRoute {
        let shrink = self.config.cell_size * 0.3;
        let mut funnel = Vec::with_capacity(portals.len() + 2);
        funnel.push((start, start));
        for (w, (p, q)) in polys.windows(2).zip(portals) {
            let (ca, cb) = (self.poly_center(w[0]), self.poly_center(w[1]));
            let dir = cb - ca;
            let len = p.distance(q);
            let s = shrink.min(len * 0.25);
            let along = (q - p).normalize_or_zero();
            let (p, q) = (p + along * s, q - along * s);
            let mid = (p + q) * 0.5;
            // Gauche = côté trigonométrique de la direction de marche.
            if cross2(dir, p - mid) > 0.0 {
                funnel.push((p, q));
            } else {
                funnel.push((q, p));
            }
        }
        funnel.push((goal, goal));
        NavRoute {
            points: string_pull(&funnel),
            polys,
        }
    }

    fn poly_center(&self, poly: PolyId) -> Vec2 {
        self.rect_world(poly)
            .map_or(Vec2::ZERO, |(a, b)| (a + b) * 0.5)
    }
}

/// Produit vectoriel 2D (positif si `b` est à gauche de `a`, sens trigonométrique).
fn cross2(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Intersection du segment `[a, b]` avec la droite `(p, q)`, ou le point du segment le
/// plus proche de `q` si la droite ne le coupe pas.
fn closest_on_segment(a: Vec2, b: Vec2, p: Vec2, q: Vec2) -> Option<Vec2> {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-12 {
        return Some(a);
    }
    let pq = q - p;
    let denom = cross2(ab, pq);
    if denom.abs() > 1e-9 {
        let t = cross2(p - a, pq) / denom;
        if (0.0..=1.0).contains(&t) {
            return Some(a + ab * t);
        }
    }
    let t = ((q - a).dot(ab) / len2).clamp(0.0, 1.0);
    Some(a + ab * t)
}

/// Algorithme de l'entonnoir (« simple stupid funnel ») : portails `(gauche, droite)`,
/// le premier et le dernier étant le départ et l'arrivée.
fn string_pull(portals: &[(Vec2, Vec2)]) -> Vec<Vec2> {
    let mut points = Vec::new();
    let Some(&(start, _)) = portals.first() else {
        return points;
    };
    points.push(start);
    let (mut apex, mut left, mut right) = (start, start, start);
    let (mut left_i, mut right_i) = (0usize, 0usize);
    let mut apex_i;
    let mut i = 1;
    while i < portals.len() {
        let (pl, pr) = portals[i];
        // Côté droit : se resserre en tournant vers la gauche.
        if cross2(right - apex, pr - apex) >= 0.0 {
            if apex == right || cross2(left - apex, pr - apex) < 0.0 {
                right = pr;
                right_i = i;
            } else {
                // Le côté droit passe la gauche : le coin gauche devient le sommet.
                if points.last() != Some(&left) {
                    points.push(left);
                }
                apex = left;
                apex_i = left_i;
                left = apex;
                right = apex;
                left_i = apex_i;
                right_i = apex_i;
                i = apex_i + 1;
                continue;
            }
        }
        // Côté gauche : se resserre en tournant vers la droite.
        if cross2(left - apex, pl - apex) <= 0.0 {
            if apex == left || cross2(right - apex, pl - apex) > 0.0 {
                left = pl;
                left_i = i;
            } else {
                if points.last() != Some(&right) {
                    points.push(right);
                }
                apex = right;
                apex_i = right_i;
                left = apex;
                right = apex;
                left_i = apex_i;
                right_i = apex_i;
                i = apex_i + 1;
                continue;
            }
        }
        i += 1;
    }
    if let Some(&(goal, _)) = portals.last()
        && points.last() != Some(&goal)
    {
        points.push(goal);
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FlatGround;

    fn config(size: f32) -> NavConfig {
        NavConfig {
            cell_size: 0.5,
            tile_cells: 16,
            agent_radius: 0.4,
            min: [0.0, 0.0],
            max: [size, size],
            ..NavConfig::default()
        }
    }

    fn flat() -> Arc<dyn Ground> {
        Arc::new(FlatGround::new(0.0))
    }

    /// Le segment `a → b` ne traverse que des cellules marchables.
    fn segment_clear(mesh: &NavMesh, a: Vec2, b: Vec2) -> bool {
        let n = (a.distance(b) / 0.05).ceil() as usize + 1;
        (0..=n).all(|i| mesh.is_walkable(a.lerp(b, i as f32 / n as f32)))
    }

    #[test]
    fn open_field_is_straight_line_and_few_regions() {
        let mesh = NavMesh::build(config(40.0), flat(), []).unwrap();
        let s = mesh.stats();
        assert_eq!(s.cells, 80 * 80);
        assert_eq!(s.walkable_cells, s.cells);
        assert_eq!(s.regions, 25, "un rectangle par tuile : {s:?}");
        let route = mesh
            .find_path(Vec2::new(1.0, 1.0), Vec2::new(39.0, 30.0))
            .unwrap();
        assert_eq!(route.points.len(), 2, "{:?}", route.points);
    }

    #[test]
    fn path_goes_around_wall_and_stays_walkable() {
        // Mur de x = 10 à 12, z = 0 à 30 : il faut passer par le haut (z > 30).
        let wall = Footprint::rect(Vec2::new(11.0, 15.0), Vec2::new(1.0, 15.0));
        let mesh = NavMesh::build(config(40.0), flat(), [(1, wall)]).unwrap();
        assert!(!mesh.is_walkable(Vec2::new(11.0, 10.0)));
        assert!(!mesh.is_walkable(Vec2::new(12.5, 10.0)), "agrandi du rayon");
        let route = mesh
            .find_path(Vec2::new(2.0, 5.0), Vec2::new(20.0, 5.0))
            .unwrap();
        assert!(route.points.len() >= 3, "{:?}", route.points);
        assert!(
            route.points.iter().any(|p| p.y > 30.0),
            "{:?}",
            route.points
        );
        for w in route.points.windows(2) {
            assert!(segment_clear(&mesh, w[0], w[1]), "{:?}", route.points);
        }
        // Proche de l'optimum : 2 × hypoténuse via le coin (≈ 31 m) + marge.
        let best = Vec2::new(2.0, 5.0).distance(Vec2::new(11.0, 31.0)) * 2.0;
        assert!(route.length() < best * 1.15, "{} vs {best}", route.length());
    }

    #[test]
    fn unreachable_and_out_of_bounds_errors_are_readable() {
        // Enclos fermé autour de (20, 20).
        let walls = [
            Footprint::rect(Vec2::new(20.0, 15.0), Vec2::new(6.0, 0.5)),
            Footprint::rect(Vec2::new(20.0, 25.0), Vec2::new(6.0, 0.5)),
            Footprint::rect(Vec2::new(15.0, 20.0), Vec2::new(0.5, 6.0)),
            Footprint::rect(Vec2::new(25.0, 20.0), Vec2::new(0.5, 6.0)),
        ];
        let mesh = NavMesh::build(
            config(40.0),
            flat(),
            walls.into_iter().enumerate().map(|(i, w)| (i as u64, w)),
        )
        .unwrap();
        let err = mesh
            .find_path(Vec2::new(2.0, 2.0), Vec2::new(20.0, 20.0))
            .unwrap_err();
        assert!(err.to_string().contains("aucun chemin"), "{err}");
        let err = mesh
            .find_path(Vec2::new(2.0, 2.0), Vec2::new(90.0, 2.0))
            .unwrap_err();
        assert!(err.to_string().contains("zone couverte"), "{err}");
    }

    #[test]
    fn dynamic_obstacle_rebuilds_only_its_tiles_and_reroutes() {
        let mut mesh = NavMesh::build(config(40.0), flat(), []).unwrap();
        let before = mesh
            .find_path(Vec2::new(2.0, 20.0), Vec2::new(38.0, 20.0))
            .unwrap();
        assert_eq!(before.points.len(), 2);
        let v = mesh.version();
        // Mur qui coupe presque toute la carte, avec un passage en z > 36.
        let wall = Footprint::rect(Vec2::new(20.0, 18.0), Vec2::new(0.5, 18.0));
        let dirty = mesh.update_obstacles([(7, Some(wall))]);
        assert!(!dirty.is_empty() && dirty.len() < 25, "{dirty:?}");
        assert!(mesh.version() > v);
        let after = mesh
            .find_path(Vec2::new(2.0, 20.0), Vec2::new(38.0, 20.0))
            .unwrap();
        assert!(
            after.points.iter().any(|p| p.y > 36.0),
            "{:?}",
            after.points
        );
        for w in after.points.windows(2) {
            assert!(segment_clear(&mesh, w[0], w[1]));
        }
        // Même obstacle à l'identique : rien à refaire. Retrait : ligne droite.
        assert!(mesh.update_obstacles([(7, Some(wall))]).is_empty());
        mesh.update_obstacles([(7, None)]);
        let back = mesh
            .find_path(Vec2::new(2.0, 20.0), Vec2::new(38.0, 20.0))
            .unwrap();
        assert_eq!(back.points.len(), 2);
        // Après reconstruction, la carte des régions est identique à une construction neuve.
        let fresh = NavMesh::build(config(40.0), flat(), []).unwrap();
        assert_eq!(mesh.region, fresh.region);
    }

    #[test]
    fn nearest_walkable_snaps_out_of_obstacle() {
        let b = Footprint::rect(Vec2::new(20.0, 20.0), Vec2::new(3.0, 3.0));
        let mesh = NavMesh::build(config(40.0), flat(), [(1, b)]).unwrap();
        let p = mesh.nearest_walkable(Vec2::new(20.0, 22.5), 10.0).unwrap();
        assert!(mesh.is_walkable(p));
        assert!(p.y > 23.0 && p.y < 25.0, "{p}");
        assert!(mesh.nearest_walkable(Vec2::new(20.0, 20.0), 1.0).is_none());
    }
}
