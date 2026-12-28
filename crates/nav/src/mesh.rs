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
//!
//! Phase 137 : des solides ([`NavSolid`]) ajoutent des étages (module `levels`) et des
//! passages ([`NavLinkDef`] : échelle, saut, ascenseur) relient des régions sans contact.

use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::sync::Arc;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::hier::{Corridor, CorridorCache, CorridorPath, PathCacheStats};
use crate::levels::{LevelTile, NavPoint, NavSolid};
use crate::links::{LinkMask, NavLinkDef};
use crate::{Footprint, Ground, NavError, Rng};

/// Aucune région (cellule non marchable).
pub(crate) const NONE: u32 = u32::MAX;
/// Bits réservés au numéro de région dans une tuile (`tile_cells² ≤ 2048`).
pub(crate) const LOCAL_BITS: u32 = 11;
/// Plafond d'expansions d'A* (évite les recherches sans fin sur une carte immense).
const MAX_EXPANSIONS: usize = 200_000;
/// Un mètre de dénivelé (escalier, rampe) coûte autant que cette distance à plat : on monte
/// un escalier environ deux fois moins vite qu'on ne marche.
pub const CLIMB_COST: f32 = 2.2;
/// Recherche d'un sol autour d'une extrémité de chemin (m).
const SNAP_RADIUS: f32 = 4.0;
/// Recherche d'un sol autour d'une extrémité de passage (m).
const LINK_SNAP_RADIUS: f32 = 1.0;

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
    /// Hauteur des agents (m) : hauteur libre exigée sous un plafond.
    pub agent_height: f32,
    /// Plus haute marche franchie sans saut (m).
    pub max_step: f32,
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
            agent_height: 1.8,
            max_step: 0.4,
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
        if !(self.agent_height > 0.1 && self.agent_height < 100.0) {
            return bad(format!(
                "agent_height = {} (attendu entre 0,1 et 100 m)",
                self.agent_height
            ));
        }
        if !(self.max_step >= 0.0 && self.max_step < self.agent_height * 0.5) {
            return bad(format!(
                "max_step = {} (attendu entre 0 et la moitié de agent_height = {})",
                self.max_step, self.agent_height
            ));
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
    /// Hauteur du sol à chaque point.
    pub heights: Vec<f32>,
    /// Régions traversées, dans l'ordre.
    pub polys: Vec<PolyId>,
    /// Passages empruntés (échelle, saut, ascenseur), dans l'ordre.
    pub links: Vec<RouteLink>,
    /// Coût en mètres de marche à plat : dénivelé et passages compris.
    pub cost: f32,
    /// Colonnes de tuiles de la carte (pour [`Self::tiles`]).
    pub(crate) columns: u32,
}

/// Passage emprunté par un chemin : il mène du point `at` au point `at + 1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RouteLink {
    /// Rang du point de départ du passage dans [`NavRoute::points`].
    pub at: usize,
    /// Le passage.
    pub link: NavLinkDef,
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
        let set: BTreeSet<u32> = self
            .polys
            .iter()
            .map(|p| p.tile() % self.columns.max(1))
            .collect();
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
    /// Régions convexes, étages compris.
    pub regions: usize,
    /// Régions portées par des solides (étages, escaliers, rampes).
    pub level_regions: usize,
    /// Solides connus.
    pub solids: usize,
    /// Passages utilisables (échelles, sauts, trajets d'ascenseur).
    pub links: usize,
    /// Tuiles.
    pub tiles: usize,
    /// Obstacles connus.
    pub obstacles: usize,
    /// Tuiles reconstruites depuis la construction initiale.
    pub tiles_rebuilt: u64,
}

/// Le navmesh : grille marchable, régions, portails, obstacles dynamiques.
pub struct NavMesh {
    pub(crate) config: NavConfig,
    pub(crate) origin: Vec2,
    pub(crate) width: usize,
    pub(crate) depth: usize,
    pub(crate) tiles_x: usize,
    pub(crate) tiles_z: usize,
    pub(crate) ground: Arc<dyn Ground>,
    pub(crate) ground_ok: Vec<bool>,
    pub(crate) walkable: Vec<bool>,
    pub(crate) region: Vec<u32>,
    pub(crate) tiles: Vec<Vec<CellRect>>,
    pub(crate) obstacles: BTreeMap<u64, Footprint>,
    pub(crate) version: u64,
    pub(crate) tiles_rebuilt: u64,
    /// Phase 137 : solides, solides par tuile, étages par tuile, passages.
    pub(crate) solids: BTreeMap<u64, NavSolid>,
    pub(crate) solid_index: BTreeMap<u32, BTreeSet<u64>>,
    pub(crate) levels: Vec<Option<Box<LevelTile>>>,
    links: Vec<ResolvedLink>,
    links_from: HashMap<PolyId, Vec<u32>>,
    link_defs: Vec<NavLinkDef>,
    /// Phase 102 : corridors partagés et hiérarchie (caches, recalculables).
    pub(crate) paths: CorridorCache,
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

/// Passage dont les deux bouts sont posés sur le navmesh.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ResolvedLink {
    pub(crate) def: NavLinkDef,
    pub(crate) from: NavPoint,
    pub(crate) to: NavPoint,
}

#[derive(Clone, Copy)]
struct Node {
    g: f32,
    parent: Option<PolyId>,
    entry: Vec2,
    /// Hauteur du point d'entrée (cartes à étages).
    height: f32,
    /// Passage emprunté pour entrer (`NONE` : portail).
    link: u32,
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
        Self::build_with_levels(config, ground, obstacles, [], [])
    }

    /// Comme [`Self::build`], avec les solides du décor (étages, escaliers, murs) et les
    /// passages (échelles, sauts, ascenseurs).
    ///
    /// # Errors
    /// [`NavError::InvalidConfig`].
    pub fn build_with_levels(
        config: NavConfig,
        ground: Arc<dyn Ground>,
        obstacles: impl IntoIterator<Item = (u64, Footprint)>,
        solids: impl IntoIterator<Item = (u64, NavSolid)>,
        links: impl IntoIterator<Item = NavLinkDef>,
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
            solids: solids.into_iter().collect(),
            solid_index: BTreeMap::new(),
            levels: Vec::new(),
            links: Vec::new(),
            links_from: HashMap::new(),
            link_defs: links.into_iter().collect(),
            paths: CorridorCache::default(),
        };
        if !mesh.solids.is_empty() && (mesh.tiles_x * mesh.tiles_z) >> (31 - LOCAL_BITS) != 0 {
            return Err(NavError::InvalidConfig(format!(
                "{} tuiles : trop pour une carte à étages ; augmentez tile_cells ou cell_size",
                mesh.tiles_x * mesh.tiles_z
            )));
        }
        mesh.index_solids();
        mesh.tiles = vec![Vec::new(); mesh.tiles_x * mesh.tiles_z];
        let all: Vec<Footprint> = mesh.obstacles.values().copied().collect();
        for footprint in &all {
            mesh.rasterize(footprint, (0, 0, width, depth));
        }
        let columns: Vec<u32> = mesh.solid_index.keys().copied().collect();
        mesh.rebuild_levels(&columns);
        for t in 0..mesh.tiles.len() {
            mesh.build_regions(t);
        }
        mesh.resolve_links();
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
            regions: self.tiles.iter().map(Vec::len).sum::<usize>() + self.level_polys().count(),
            level_regions: self.level_polys().count(),
            solids: self.solids.len(),
            links: self.links.len(),
            tiles: self.tiles.len(),
            obstacles: self.obstacles.len(),
            tiles_rebuilt: self.tiles_rebuilt,
        }
    }

    /// Distance d'agrandissement des obstacles : rayon de l'agent + demi-diagonale de
    /// cellule (garantit qu'un agent dans une cellule marchable n'entre jamais dans
    /// l'empreinte d'un obstacle).
    pub(crate) fn inflate(&self) -> f32 {
        self.config.agent_radius + self.config.cell_size * std::f32::consts::FRAC_1_SQRT_2
    }

    pub(crate) fn cell_center(&self, x: usize, z: usize) -> Vec2 {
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
        if poly.tile() as usize >= self.tiles.len() {
            return self.level_rect(poly);
        }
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
        self.tiles
            .iter()
            .enumerate()
            .flat_map(|(t, rects)| {
                (0..rects.len()).map(move |i| PolyId(((t as u32) << LOCAL_BITS) | i as u32))
            })
            .chain(self.level_polys())
    }

    /// Hauteur du sol en `p`.
    #[must_use]
    pub fn height(&self, p: Vec2) -> f32 {
        self.ground.height(p.x, p.y)
    }

    pub(crate) fn tile_bounds(&self, t: usize) -> (usize, usize, usize, usize) {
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
                let c = self.cell_center(x, z);
                if footprint.contains(c, inflate)
                    && (footprint.vertical.is_none()
                        || footprint.blocks_height(
                            self.ground.height(c.x, c.y),
                            self.config.agent_height,
                            self.config.max_step,
                        ))
                {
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

    pub(crate) fn tiles_touching(&self, min: Vec2, max: Vec2, out: &mut BTreeSet<u32>) {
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
        self.read_ground(&dirty);
        dirty
    }

    /// Relit le sol de ces tuiles et les reconstruit.
    fn read_ground(&mut self, dirty: &BTreeSet<u32>) {
        if dirty.is_empty() {
            return;
        }
        for &t in dirty {
            let (x0, z0, x1, z1) = self.tile_bounds(t as usize);
            for z in z0..z1 {
                for x in x0..x1 {
                    let c = self.cell_center(x, z);
                    self.ground_ok[z * self.width + x] = !self.ground.is_blocked(c.x, c.y)
                        && self.ground.slope_degrees(c.x, c.y) <= self.config.max_slope_degrees;
                }
            }
        }
        self.rebuild_tiles(dirty);
    }

    /// Un autre sol, différent de l'ancien seulement dans les rectangles `changed`. Renvoie les
    /// tuiles reconstruites.
    pub fn change_ground(
        &mut self,
        ground: Arc<dyn Ground>,
        changed: &[(Vec2, Vec2)],
    ) -> BTreeSet<u32> {
        self.ground = ground;
        let mut dirty = BTreeSet::new();
        for (min, max) in changed {
            self.tiles_touching(*min, *max, &mut dirty);
        }
        self.read_ground(&dirty);
        dirty
    }

    /// Obstacles qui touchent la tuile de bornes `bounds` (en cellules).
    pub(crate) fn obstacles_near(&self, bounds: (usize, usize, usize, usize)) -> Vec<Footprint> {
        let inflate = self.inflate();
        let cs = self.config.cell_size;
        let tmin = self.origin + Vec2::new(bounds.0 as f32, bounds.1 as f32) * cs;
        let tmax = tmin + Vec2::splat(self.config.tile_cells as f32 * cs);
        self.obstacles
            .values()
            .filter(|f| {
                let (a, b) = f.aabb(inflate);
                a.x <= tmax.x && b.x >= tmin.x && a.y <= tmax.y && b.y >= tmin.y
            })
            .copied()
            .collect()
    }

    fn rebuild_tiles(&mut self, dirty: &BTreeSet<u32>) {
        for &t in dirty {
            let bounds = self.tile_bounds(t as usize);
            let (x0, z0, x1, z1) = bounds;
            for z in z0..z1 {
                let row = z * self.width;
                self.walkable[row + x0..row + x1]
                    .copy_from_slice(&self.ground_ok[row + x0..row + x1]);
            }
            for f in &self.obstacles_near(bounds) {
                self.rasterize(f, bounds);
            }
        }
        let columns: Vec<u32> = dirty.iter().copied().collect();
        self.rebuild_levels(&columns);
        for &t in dirty {
            self.build_regions(t as usize);
            self.tiles_rebuilt += 1;
        }
        self.version += 1;
        self.paths.invalidate();
        self.resolve_links();
    }

    /// Recalcule les étages de ces tuiles (en parallèle) et ferme les cellules du sol naturel
    /// prises dans un solide.
    fn rebuild_levels(&mut self, columns: &[u32]) {
        if self.solids.is_empty() {
            self.levels.clear();
            return;
        }
        self.levels.resize(self.tiles.len(), None);
        let scans = {
            let mesh = &*self;
            se_core::par_map(columns, 1, |_, t| mesh.scan_levels(*t as usize))
        };
        for (&t, (tile, blocked)) in columns.iter().zip(scans) {
            self.levels[t as usize] = tile;
            for cell in blocked {
                self.walkable[cell] = false;
            }
        }
    }

    fn index_solids(&mut self) {
        let mut index: BTreeMap<u32, BTreeSet<u64>> = BTreeMap::new();
        for (key, solid) in &self.solids {
            let mut tiles = BTreeSet::new();
            self.solid_tiles(solid, &mut tiles);
            for t in tiles {
                index.entry(t).or_default().insert(*key);
            }
        }
        self.solid_index = index;
    }

    /// Ajoute, déplace (`Some`) ou retire (`None`) des solides, puis reconstruit les tuiles
    /// touchées. Renvoie ces tuiles (vide si rien n'a changé).
    pub fn update_solids(
        &mut self,
        changes: impl IntoIterator<Item = (u64, Option<NavSolid>)>,
    ) -> BTreeSet<u32> {
        let mut dirty = BTreeSet::new();
        for (key, solid) in changes {
            if self.solids.get(&key) == solid.as_ref() {
                continue;
            }
            let old = match solid {
                Some(s) => {
                    self.solid_tiles(&s, &mut dirty);
                    self.solids.insert(key, s)
                }
                None => self.solids.remove(&key),
            };
            if let Some(old) = old {
                self.solid_tiles(&old, &mut dirty);
            }
        }
        if !dirty.is_empty() {
            self.index_solids();
            self.rebuild_tiles(&dirty);
        }
        dirty
    }

    /// Passages déclarés.
    #[must_use]
    pub fn links(&self) -> &[NavLinkDef] {
        &self.link_defs
    }

    /// Passages déclarés dont un bout n'est pas sur le navmesh (mal placés, ou bouchés).
    #[must_use]
    pub fn broken_links(&self) -> Vec<NavLinkDef> {
        self.link_defs
            .iter()
            .filter(|d| !self.links.iter().any(|l| l.def == **d))
            .copied()
            .collect()
    }

    pub(crate) fn resolved_links(&self) -> &[ResolvedLink] {
        &self.links
    }

    /// Remplace les passages. Renvoie les tuiles des passages ajoutés ou retirés (vide si
    /// rien n'a changé).
    pub fn set_links(&mut self, links: &[NavLinkDef]) -> BTreeSet<u32> {
        let mut dirty = BTreeSet::new();
        if self.link_defs == links {
            return dirty;
        }
        for (list, other) in [(&self.link_defs[..], links), (links, &self.link_defs[..])] {
            for link in list.iter().filter(|l| !other.contains(l)) {
                for end in [link.from, link.to] {
                    let p = Vec2::new(end.x, end.z);
                    self.tiles_touching(p, p, &mut dirty);
                }
            }
        }
        self.link_defs = links.to_vec();
        self.version += 1;
        self.paths.invalidate();
        self.resolve_links();
        dirty
    }

    /// Pose les bouts des passages sur les régions courantes.
    fn resolve_links(&mut self) {
        self.links.clear();
        self.links_from.clear();
        for def in &self.link_defs {
            if def.max_radius > 0.0 && self.config.agent_radius > def.max_radius {
                continue;
            }
            let (Some(from), Some(to)) = (
                self.locate(def.from, LINK_SNAP_RADIUS),
                self.locate(def.to, LINK_SNAP_RADIUS),
            ) else {
                continue;
            };
            // Un bout tombé à un autre étage : passage inutilisable.
            if (from.height - def.from.y).abs() > 1.0 || (to.height - def.to.y).abs() > 1.0 {
                continue;
            }
            self.links_from
                .entry(from.poly)
                .or_default()
                .push(self.links.len() as u32);
            self.links.push(ResolvedLink {
                def: *def,
                from,
                to,
            });
        }
    }

    /// Appelle `f(voisine, a, b)` pour chaque portail de la région : segment `[a, b]`
    /// partagé avec une région voisine (y compris dans une autre tuile).
    pub fn for_each_portal(&self, poly: PolyId, mut f: impl FnMut(PolyId, Vec2, Vec2)) {
        let Some(r) = self.rect(poly) else {
            return;
        };
        if self.has_levels() {
            self.for_each_level_portal(poly, r, &mut f);
            return;
        }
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
        // Point très loin de la carte : borné pour que les sommes ci-dessous tiennent.
        let cell = |v: f32| (v as i64).clamp(-(1 << 40), 1 << 40);
        let (cx, cz) = (cell(f.x), cell(f.y));
        let (last_x, last_z) = (self.width as i64 - 1, self.depth as i64 - 1);
        // Seuls les anneaux qui croisent la carte comptent, quel que soit le rayon demandé.
        let first = (-cx).max(cx - last_x).max(-cz).max(cz - last_z).max(1);
        let farthest = cx.max(last_x - cx).max(cz).max(last_z - cz);
        let rings = ((max_radius / cs).ceil() as i64).min(farthest);
        let mut best: Option<(f32, Vec2)> = None;
        for ring in first..=rings {
            for z in (cz - ring).max(0)..=(cz + ring).min(last_z) {
                let edge = (z - cz).abs() == ring;
                let step = if edge { 1 } else { 2 * ring };
                let from = if edge { (cx - ring).max(0) } else { cx - ring };
                let mut x = from;
                while x <= (cx + ring).min(last_x) {
                    if x >= 0 && self.cell_walkable(x as usize, z as usize) {
                        let c = self.cell_center(x as usize, z as usize);
                        let d = c.distance_squared(p);
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, c));
                        }
                    }
                    x += step;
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

    /// Pose les extrémités d'un chemin : `y` à `None` = sol naturel.
    fn endpoint(&self, p: Vec2, y: Option<f32>) -> Result<NavPoint, NavError> {
        if let Some(y) = y.filter(|_| self.has_levels()) {
            if self.cell_of(p).is_none() {
                return Err(self.out_of_bounds(p));
            }
            return self
                .locate(Vec3::new(p.x, y, p.y), SNAP_RADIUS)
                .ok_or(NavError::NotWalkable {
                    x: p.x,
                    z: p.y,
                    radius: SNAP_RADIUS,
                });
        }
        let position = self.snap(p)?;
        let poly = self.poly_at(position).ok_or(NavError::NotWalkable {
            x: p.x,
            z: p.y,
            radius: SNAP_RADIUS,
        })?;
        Ok(NavPoint {
            position,
            height: self.height(position),
            poly,
            rank: 0,
        })
    }

    /// Chemin le plus court (approché) de `from` à `to`, au niveau du sol naturel. Les
    /// extrémités sont recalées sur le navmesh.
    ///
    /// Phase 102 : le corridor (suite de régions) est cherché entre les centres de la
    /// cellule de départ et de celle d'arrivée, par la hiérarchie de grappes (HPA*) pour un
    /// long trajet, puis gardé dans un cache partagé ; seul l'entonnoir est refait avec les
    /// vrais points. Le résultat ne dépend que des deux points et de la version du navmesh.
    ///
    /// # Errors
    /// Point hors zone ou non marchable, ou points non reliés.
    pub fn find_path(&self, from: Vec2, to: Vec2) -> Result<NavRoute, NavError> {
        self.route(
            self.endpoint(from, None)?,
            self.endpoint(to, None)?,
            LinkMask::ALL,
        )
    }

    /// Phase 137 : chemin entre deux points du monde, à n'importe quel étage, par les
    /// passages permis (`allowed`).
    ///
    /// # Errors
    /// Point hors zone ou sans sol proche, ou points non reliés.
    pub fn find_path_3d(
        &self,
        from: Vec3,
        to: Vec3,
        allowed: LinkMask,
    ) -> Result<NavRoute, NavError> {
        self.route(
            self.endpoint(Vec2::new(from.x, from.z), Some(from.y))?,
            self.endpoint(Vec2::new(to.x, to.z), Some(to.y))?,
            allowed,
        )
    }

    /// Clé d'un sol dans le cache de corridors : cellule et rang dans la colonne.
    fn spot_key(&self, p: &NavPoint) -> Result<(u64, Vec2), NavError> {
        let (x, z) = self
            .cell_of(p.position)
            .ok_or_else(|| self.out_of_bounds(p.position))?;
        Ok((
            (z * self.width + x) as u64 | (u64::from(p.rank) << 32),
            self.cell_center(x, z),
        ))
    }

    fn route(
        &self,
        start: NavPoint,
        goal: NavPoint,
        allowed: LinkMask,
    ) -> Result<NavRoute, NavError> {
        let single = |poly| CorridorPath {
            polys: vec![poly],
            links: Vec::new(),
        };
        if start.poly == goal.poly {
            return Ok(self.build_route(start, goal, &single(start.poly)));
        }
        let ((a_key, a), (b_key, b)) = (self.spot_key(&start)?, self.spot_key(&goal)?);
        // Sans passage, le masque ne change rien : une seule entrée de cache.
        let mask = if self.links.is_empty() { 0 } else { allowed.0 };
        let key = (a_key | (u64::from(mask) << 56), b_key);
        let corridor = match self.paths.get(key) {
            Some(c) => c,
            None => {
                let from = NavPoint {
                    position: a,
                    ..start
                };
                let to = NavPoint {
                    position: b,
                    ..goal
                };
                let c = self.corridor(&from, &to, allowed);
                self.paths.put(key, c.clone());
                c
            }
        };
        match corridor {
            Ok(path) => Ok(self.build_route(start, goal, &path)),
            Err(explored) => Err(self.no_path(&start, &goal, explored)),
        }
    }

    fn no_path(&self, from: &NavPoint, to: &NavPoint, explored: usize) -> NavError {
        NavError::NoPath {
            from_x: from.position.x,
            from_z: from.position.y,
            to_x: to.position.x,
            to_z: to.position.y,
            explored,
        }
    }

    /// Chemin sans hiérarchie ni cache : A* complet guidé par les vrais points (référence
    /// des bancs et des tests de qualité).
    ///
    /// # Errors
    /// Comme [`Self::find_path`].
    pub fn find_path_direct(&self, from: Vec2, to: Vec2) -> Result<NavRoute, NavError> {
        let (start, goal) = (self.endpoint(from, None)?, self.endpoint(to, None)?);
        match self.astar(&start, &goal, LinkMask::ALL, None) {
            Ok(path) => Ok(self.build_route(start, goal, &path)),
            Err(explored) => Err(self.no_path(&start, &goal, explored)),
        }
    }

    /// Corridor de `from` à `to` : pur, même entrée, même sortie.
    fn corridor(&self, from: &NavPoint, to: &NavPoint, allowed: LinkMask) -> Corridor {
        let tiles_x = self.tiles_x as i64;
        let n = self.column_count();
        let (ta, tb) = (
            i64::from(from.poly.tile() % n),
            i64::from(to.poly.tile() % n),
        );
        let far = (ta % tiles_x - tb % tiles_x)
            .abs()
            .max((ta / tiles_x - tb / tiles_x).abs())
            >= 2;
        if far {
            let h = self.paths.hierarchy(self);
            if let (Some(ca), Some(cb)) = (h.cluster_of(from.poly), h.cluster_of(to.poly)) {
                // Grappes non reliées = régions non reliées : inutile de chercher plus loin.
                let path = h.cluster_path(ca, cb).ok_or(0usize)?;
                self.paths
                    .hierarchical
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mask = h.corridor_mask(&path);
                let allow = |p: PolyId| h.cluster_of(p).is_some_and(|c| mask[c as usize]);
                if let Ok(path) = self.astar(from, to, allowed, Some(&allow)) {
                    return Ok(path.into());
                }
            }
        }
        self.astar(from, to, allowed, None).map(Into::into)
    }

    /// Portail entre deux régions qui se touchent (le plus long s'il y en a plusieurs).
    fn portal_between(&self, from: PolyId, to: PolyId) -> (Vec2, Vec2) {
        let mut best: Option<(Vec2, Vec2)> = None;
        self.for_each_portal(from, |next, a, b| {
            if next == to && best.is_none_or(|(p, q)| a.distance(b) > p.distance(q)) {
                best = Some((a, b));
            }
        });
        best.unwrap_or_else(|| {
            let c = (self.poly_center(from) + self.poly_center(to)) * 0.5;
            (c, c)
        })
    }

    /// Coût d'un déplacement à pied entre deux points d'un même tronçon.
    fn walk_cost(&self, a: Vec2, ya: f32, b: Vec2, yb: f32) -> f32 {
        a.distance(b) + (yb - ya).abs() * CLIMB_COST
    }

    /// A* sur les régions (limité à `allow` s'il est donné), par les portails et les
    /// passages permis. Renvoie le corridor, ou le nombre d'expansions en cas d'échec.
    fn astar(
        &self,
        from: &NavPoint,
        to: &NavPoint,
        allowed: LinkMask,
        allow: Option<&dyn Fn(PolyId) -> bool>,
    ) -> Result<CorridorPath, usize> {
        let levels = self.has_levels();
        let goal = to.position;
        // Distance à vol d'oiseau : jamais plus que le vrai coût.
        let guess = |p: Vec2, y: f32| {
            if levels {
                Vec3::new(p.x, y, p.y).distance(to.world())
            } else {
                p.distance(goal)
            }
        };
        let mut nodes: HashMap<PolyId, Node> = HashMap::new();
        let mut open: BinaryHeap<std::cmp::Reverse<(u32, PolyId)>> = BinaryHeap::new();
        nodes.insert(
            from.poly,
            Node {
                g: 0.0,
                parent: None,
                entry: from.position,
                height: from.height,
                link: NONE,
                closed: false,
            },
        );
        open.push(std::cmp::Reverse((
            guess(from.position, from.height).to_bits(),
            from.poly,
        )));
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
            let (g, entry, height) = (node.g, node.entry, node.height);
            if poly == to.poly {
                found = true;
                break;
            }
            expansions += 1;
            if expansions > MAX_EXPANSIONS {
                break;
            }
            let mut reach = |next: PolyId, ng: f32, cross: Vec2, y: f32, link: u32| {
                if nodes.get(&next).is_none_or(|n| !n.closed && ng < n.g) {
                    nodes.insert(
                        next,
                        Node {
                            g: ng,
                            parent: Some(poly),
                            entry: cross,
                            height: y,
                            link,
                            closed: false,
                        },
                    );
                    let f = ng + guess(cross, y);
                    open.push(std::cmp::Reverse((f.to_bits(), next)));
                }
            };
            self.for_each_portal(poly, |next, a, b| {
                if allow.is_some_and(|ok| !ok(next)) {
                    return;
                }
                // Point d'entrée : le point du portail le plus proche de la droite
                // entrée → but, borné au segment (meilleure estimation qu'un milieu).
                let cross = closest_on_segment(a, b, entry, goal).unwrap_or((a + b) * 0.5);
                let (y, ng) = if levels {
                    let y = self.poly_height(next, cross);
                    (y, g + self.walk_cost(entry, height, cross, y))
                } else {
                    (0.0, g + entry.distance(cross))
                };
                reach(next, ng, cross, y, NONE);
            });
            for &i in self.links_from.get(&poly).into_iter().flatten() {
                let link = &self.links[i as usize];
                if !allowed.allows(link.def.kind) || allow.is_some_and(|ok| !ok(link.to.poly)) {
                    continue;
                }
                let walk = self.walk_cost(entry, height, link.from.position, link.from.height);
                let cost = link
                    .def
                    .cost
                    .max(link.from.world().distance(link.to.world()));
                reach(
                    link.to.poly,
                    g + walk + cost,
                    link.to.position,
                    link.to.height,
                    i,
                );
            }
        }
        if !found {
            return Err(expansions);
        }
        // Corridor : de l'arrivée vers le départ.
        let mut polys = vec![to.poly];
        let mut entries = Vec::new();
        let mut cur = to.poly;
        while let Some(node) = nodes.get(&cur) {
            let Some(parent) = node.parent else {
                break;
            };
            entries.push(node.link);
            polys.push(parent);
            cur = parent;
        }
        polys.reverse();
        entries.reverse();
        let links = entries
            .iter()
            .enumerate()
            .filter(|(_, l)| **l != NONE)
            .map(|(i, l)| (i as u32, *l))
            .collect();
        Ok(CorridorPath { polys, links })
    }

    /// Chemin le long d'un corridor : un entonnoir par tronçon à pied, un point de départ et
    /// un point d'arrivée par passage.
    fn build_route(&self, start: NavPoint, goal: NavPoint, path: &CorridorPath) -> NavRoute {
        let mut route = NavRoute {
            points: Vec::new(),
            heights: Vec::new(),
            polys: path.polys.clone(),
            links: Vec::new(),
            cost: 0.0,
            columns: self.column_count(),
        };
        let mut from = start;
        let mut first = 0usize;
        for &(i, link) in &path.links {
            let i = i as usize;
            let link = &self.links[link as usize];
            self.walk_leg(from, link.from, &path.polys[first..=i], &mut route);
            route.links.push(RouteLink {
                at: route.points.len() - 1,
                link: NavLinkDef {
                    from: link.from.world(),
                    to: link.to.world(),
                    ..link.def
                },
            });
            route.cost += link.def.cost;
            from = link.to;
            first = i + 1;
        }
        self.walk_leg(from, goal, &path.polys[first..], &mut route);
        route
    }

    /// Ajoute au chemin le tronçon à pied `from → to` le long de `polys`.
    fn walk_leg(&self, from: NavPoint, to: NavPoint, polys: &[PolyId], route: &mut NavRoute) {
        let points = if polys.len() <= 1 {
            vec![from.position, to.position]
        } else {
            self.funnel_points(from.position, to.position, polys)
        };
        let last = points.len() - 1;
        let mut region = 0;
        let mut previous: Option<(Vec2, f32)> = None;
        for (i, p) in points.into_iter().enumerate() {
            let y = if i == 0 {
                from.height
            } else if i == last {
                to.height
            } else if self.has_levels() {
                // Les coins suivent le corridor : première région qui touche le point.
                let eps = self.config.cell_size * 0.35;
                while region + 1 < polys.len()
                    && !self
                        .rect_world(polys[region])
                        .is_some_and(|(a, b)| p.cmpge(a - eps).all() && p.cmple(b + eps).all())
                {
                    region += 1;
                }
                self.poly_height(polys[region], p)
            } else {
                self.height(p)
            };
            if let Some((q, yq)) = previous {
                route.cost += if self.has_levels() {
                    self.walk_cost(q, yq, p, y)
                } else {
                    q.distance(p)
                };
            }
            previous = Some((p, y));
            route.points.push(p);
            route.heights.push(y);
        }
    }

    /// Entonnoir le long d'un corridor.
    fn funnel_points(&self, start: Vec2, goal: Vec2, polys: &[PolyId]) -> Vec<Vec2> {
        let shrink = self.config.cell_size * 0.3;
        let mut funnel = Vec::with_capacity(polys.len() + 1);
        funnel.push((start, start));
        for w in polys.windows(2) {
            let (p, q) = self.portal_between(w[0], w[1]);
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
        let mut points = string_pull(&funnel);
        if !self.has_levels() {
            self.leave_edges(&mut points);
        }
        points
    }

    /// Deux coins d'un même mur sont sur la même arête de cellules : le tronçon qui les relie
    /// longe cette arête, et l'arrondi le place d'un côté ou de l'autre. Il est décalé d'un
    /// dixième de cellule du côté marchable, pour que chaque coin voie vraiment le suivant.
    fn leave_edges(&self, points: &mut [Vec2]) {
        let last = points.len().saturating_sub(1);
        for i in 1..points.len() {
            let (a, b) = (points[i - 1], points[i]);
            if (a.x != b.x && a.y != b.y) || self.segment_walkable(a, b) {
                continue;
            }
            let aside = (b - a).perp().normalize_or_zero() * self.config.cell_size * 0.1;
            let shift = [aside, -aside]
                .into_iter()
                .find(|s| self.segment_walkable(a + *s, b + *s));
            for k in [i - 1, i] {
                // Le départ et l'arrivée ne bougent pas.
                if k > 0 && k < last {
                    points[k] += shift.unwrap_or(Vec2::ZERO);
                }
            }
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
    fn every_corner_of_a_path_sees_the_next_one() {
        // Un trottoir de part et d'autre d'une rue, qui ne se traverse que par un passage : les
        // deux coins du passage sont sur la même arête de cellules.
        let street =
            |z: f32, depth: f32| Footprint::rect(Vec2::new(20.0, z), Vec2::new(1.5, depth));
        let obstacles = [(1, street(7.5, 7.5)), (2, street(29.5, 9.5))];
        let mesh = NavMesh::build(config(40.0), flat(), obstacles).unwrap();
        let (a, b) = (Vec2::new(16.5, 22.0), Vec2::new(23.5, 22.0));
        for (from, to) in [(a, b), (b, a)] {
            let points = mesh.find_path(from, to).unwrap().points;
            assert_eq!(points.len(), 4, "{points:?}");
            for w in points.windows(2) {
                assert!(mesh.segment_walkable(w[0], w[1]), "{points:?}");
            }
        }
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
        // Rayon démesuré, point hors de la carte : la recherche reste sur la carte.
        let start = std::time::Instant::now();
        let edge = mesh
            .nearest_walkable(Vec2::new(-300.0, 20.0), 1e30)
            .unwrap();
        assert!(edge.x < 1.0 && (edge.y - 20.0).abs() < 1.0, "{edge}");
        for far in [Vec2::splat(1e30), Vec2::NAN, Vec2::splat(f32::INFINITY)] {
            let _ = mesh.nearest_walkable(far, f32::INFINITY);
        }
        let blocked = Footprint::rect(Vec2::new(20.0, 20.0), Vec2::new(60.0, 60.0));
        let full = NavMesh::build(config(40.0), flat(), [(1, blocked)]).unwrap();
        assert!(full.nearest_walkable(Vec2::splat(20.0), 1e30).is_none());
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    }
}
