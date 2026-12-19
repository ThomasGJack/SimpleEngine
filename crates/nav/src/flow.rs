//! Flow fields pour les foules : un champ d'intégration (distance au but par cellule) et des
//! directions, calculés une fois par destination et partagés par tous les agents qui y vont.
//!
//! La grille est celle du navmesh grossie de `flow_factor` (une cellule grossière est
//! marchable si l'une de ses cellules fines l'est : les passages étroits restent ouverts ;
//! le déplacement des agents reste vérifié sur la grille fine).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

use glam::Vec2;

use crate::{NavError, NavMesh};

const UNREACHED: u16 = u16::MAX;
const STRAIGHT: u32 = 5;
const DIAGONAL: u32 = 7;
const DIRS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// Champ de directions vers une destination.
#[derive(Debug, Clone)]
pub struct FlowField {
    goal: Vec2,
    origin: Vec2,
    cell: f32,
    width: usize,
    depth: usize,
    walkable: Arc<Vec<bool>>,
    cost: Vec<u16>,
    version: u64,
}

impl FlowField {
    /// Calcule le champ vers `goal` (recalé sur le navmesh) : Dijkstra 8 voisins, sans
    /// couper les coins.
    ///
    /// # Errors
    /// But hors zone ou non marchable.
    pub fn build(mesh: &NavMesh, goal: Vec2) -> Result<Self, NavError> {
        Self::build_on(mesh, goal, Arc::new(coarse_walkable(mesh)))
    }

    /// Comme [`FlowField::build`], avec la grille grossière déjà calculée (partagée par
    /// tous les champs d'une même version du navmesh).
    ///
    /// # Errors
    /// But hors zone ou non marchable.
    pub fn build_on(
        mesh: &NavMesh,
        goal: Vec2,
        walkable: Arc<Vec<bool>>,
    ) -> Result<Self, NavError> {
        let goal = mesh.snap(goal)?;
        let factor = mesh.config().flow_factor.max(1) as usize;
        let (fw, fd) = mesh.grid_size();
        let (width, depth) = (fw.div_ceil(factor), fd.div_ceil(factor));
        if walkable.len() != width * depth {
            return Err(NavError::InvalidConfig(format!(
                "grille de flow field de {} cellules, {} attendues",
                walkable.len(),
                width * depth
            )));
        }
        let cell = mesh.config().cell_size * factor as f32;
        let mut field = Self {
            goal,
            origin: mesh.origin(),
            cell,
            width,
            depth,
            walkable,
            cost: vec![UNREACHED; width * depth],
            version: mesh.version(),
        };
        let Some(start) = field.index_of(goal) else {
            return Err(NavError::NotWalkable {
                x: goal.x,
                z: goal.y,
                radius: 0.0,
            });
        };
        let mut dist = vec![u32::MAX; width * depth];
        let mut heap = BinaryHeap::new();
        dist[start] = 0;
        heap.push(Reverse((0u32, start as u32)));
        while let Some(Reverse((d, i))) = heap.pop() {
            let i = i as usize;
            if d > dist[i] {
                continue;
            }
            let (x, z) = ((i % width) as i32, (i / width) as i32);
            for (k, &(dx, dz)) in DIRS.iter().enumerate() {
                let Some(n) = field.idx(x + dx, z + dz) else {
                    continue;
                };
                if !field.walkable[n] {
                    continue;
                }
                if k >= 4
                    && !(field.idx(x + dx, z).is_some_and(|a| field.walkable[a])
                        && field.idx(x, z + dz).is_some_and(|b| field.walkable[b]))
                {
                    continue;
                }
                let nd = d + if k >= 4 { DIAGONAL } else { STRAIGHT };
                if nd < dist[n] {
                    dist[n] = nd;
                    heap.push(Reverse((nd, n as u32)));
                }
            }
        }
        for (c, d) in field.cost.iter_mut().zip(dist) {
            *c = u16::try_from(d).unwrap_or(UNREACHED - 1).min(UNREACHED - 1);
            if d == u32::MAX {
                *c = UNREACHED;
            }
        }
        Ok(field)
    }

    fn idx(&self, x: i32, z: i32) -> Option<usize> {
        (x >= 0 && z >= 0 && (x as usize) < self.width && (z as usize) < self.depth)
            .then(|| z as usize * self.width + x as usize)
    }

    fn coords(&self, p: Vec2) -> Option<(i32, i32)> {
        let f = ((p - self.origin) / self.cell).floor();
        f.is_finite().then_some((f.x as i32, f.y as i32))
    }

    fn index_of(&self, p: Vec2) -> Option<usize> {
        let (x, z) = self.coords(p)?;
        self.idx(x, z)
    }

    /// Destination (recalée).
    #[must_use]
    pub fn goal(&self) -> Vec2 {
        self.goal
    }

    /// Version du navmesh au moment du calcul.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Distance de marche estimée jusqu'au but (m), `None` si injoignable.
    #[must_use]
    pub fn distance(&self, p: Vec2) -> Option<f32> {
        let c = self.cost[self.index_of(p)?];
        (c != UNREACHED).then(|| f32::from(c) / STRAIGHT as f32 * self.cell)
    }

    /// Direction de la cellule `i` : vers la voisine la plus proche du but.
    fn cell_dir(&self, x: i32, z: i32) -> Option<Vec2> {
        let i = self.idx(x, z)?;
        let own = self.cost[i];
        if own == UNREACHED {
            return None;
        }
        let mut best = (own, None);
        for (k, &(dx, dz)) in DIRS.iter().enumerate() {
            let Some(n) = self.idx(x + dx, z + dz) else {
                continue;
            };
            if k >= 4
                && !(self.idx(x + dx, z).is_some_and(|a| self.walkable[a])
                    && self.idx(x, z + dz).is_some_and(|b| self.walkable[b]))
            {
                continue;
            }
            if self.cost[n] < best.0 {
                best = (self.cost[n], Some((dx, dz)));
            }
        }
        best.1
            .map(|(dx, dz)| Vec2::new(dx as f32, dz as f32).normalize())
    }

    /// Direction à suivre en `p` (unitaire), mélange bilinéaire des cellules voisines ;
    /// tout droit près du but. `None` si `p` est hors du champ ou ne peut pas l'atteindre.
    #[must_use]
    pub fn direction(&self, p: Vec2) -> Option<Vec2> {
        let to_goal = self.goal - p;
        if to_goal.length() < self.cell * 1.5 {
            return Some(to_goal.normalize_or_zero());
        }
        let (x, z) = self.coords(p)?;
        let own = self.cell_dir(x, z)?;
        // Mélange avec les 3 cellules les plus proches pour lisser la marche en escalier.
        let f = (p - self.origin) / self.cell - Vec2::new(x as f32 + 0.5, z as f32 + 0.5);
        let (sx, sz) = (
            if f.x >= 0.0 { 1 } else { -1 },
            if f.y >= 0.0 { 1 } else { -1 },
        );
        let (tx, tz) = (f.x.abs(), f.y.abs());
        let mut sum = own * (1.0 - tx) * (1.0 - tz);
        for (dx, dz, w) in [
            (sx, 0, tx * (1.0 - tz)),
            (0, sz, (1.0 - tx) * tz),
            (sx, sz, tx * tz),
        ] {
            sum += self.cell_dir(x + dx, z + dz).unwrap_or(own) * w;
        }
        Some(sum.normalize_or(own))
    }
}

/// Grille grossière des flow fields : une cellule est marchable si l'une de ses cellules
/// fines l'est.
#[must_use]
pub fn coarse_walkable(mesh: &NavMesh) -> Vec<bool> {
    let factor = mesh.config().flow_factor.max(1) as usize;
    let (fw, fd) = mesh.grid_size();
    let (width, depth) = (fw.div_ceil(factor), fd.div_ceil(factor));
    let mut walkable = vec![false; width * depth];
    for (i, w) in walkable.iter_mut().enumerate() {
        let (cx, cz) = (i % width, i / width);
        *w = (0..factor)
            .any(|dz| (0..factor).any(|dx| mesh.cell_walkable(cx * factor + dx, cz * factor + dz)));
    }
    walkable
}

/// Cache des flow fields par destination (cellule grossière), vidé quand le navmesh change.
#[derive(Debug, Default)]
pub struct FlowCache {
    fields: BTreeMap<(i32, i32), (Arc<FlowField>, u64)>,
    clock: u64,
    version: u64,
    coarse: Option<Arc<Vec<bool>>>,
    /// Nombre maximal de champs gardés (les moins récemment utilisés sont oubliés).
    pub capacity: usize,
    /// Champs calculés depuis la création.
    pub built: u64,
}

impl FlowCache {
    /// Cache de `capacity` champs.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            ..Self::default()
        }
    }

    /// Champs en cache.
    #[must_use]
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// `true` si le cache est vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Oublie tous les champs.
    pub fn clear(&mut self) {
        self.fields.clear();
    }

    fn key(mesh: &NavMesh, goal: Vec2) -> (i32, i32) {
        let cell = mesh.config().cell_size * mesh.config().flow_factor.max(1) as f32;
        let f = ((goal - mesh.origin()) / cell).floor();
        (f.x as i32, f.y as i32)
    }

    /// Champ vers `goal` : en cache, ou calculé si `budget > 0` (décrémenté). `Ok(None)` :
    /// budget épuisé pour ce tick, réessayer au suivant.
    ///
    /// # Errors
    /// But non marchable.
    pub fn get(
        &mut self,
        mesh: &NavMesh,
        goal: Vec2,
        budget: &mut u32,
    ) -> Result<Option<Arc<FlowField>>, NavError> {
        if self.version != mesh.version() {
            self.fields.clear();
            self.coarse = None;
            self.version = mesh.version();
        }
        self.clock += 1;
        let key = Self::key(mesh, goal);
        if let Some((field, used)) = self.fields.get_mut(&key) {
            *used = self.clock;
            return Ok(Some(field.clone()));
        }
        if *budget == 0 {
            return Ok(None);
        }
        *budget -= 1;
        let coarse = self
            .coarse
            .get_or_insert_with(|| Arc::new(coarse_walkable(mesh)))
            .clone();
        let field = Arc::new(FlowField::build_on(mesh, goal, coarse)?);
        self.built += 1;
        if self.fields.len() >= self.capacity.max(1)
            && let Some(old) = self
                .fields
                .iter()
                .min_by_key(|(k, (_, used))| (*used, **k))
                .map(|(k, _)| *k)
        {
            self.fields.remove(&old);
        }
        self.fields.insert(key, (field.clone(), self.clock));
        Ok(Some(field))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlatGround, Footprint, NavConfig};

    fn mesh() -> NavMesh {
        let config = NavConfig {
            min: [0.0, 0.0],
            max: [40.0, 40.0],
            tile_cells: 16,
            ..NavConfig::default()
        };
        let wall = Footprint::rect(Vec2::new(20.0, 15.0), Vec2::new(1.0, 15.0));
        NavMesh::build(config, Arc::new(FlatGround::new(0.0)), [(1, wall)]).unwrap()
    }

    #[test]
    fn following_the_field_reaches_goal_around_wall() {
        let mesh = mesh();
        let field = FlowField::build(&mesh, Vec2::new(35.0, 5.0)).unwrap();
        let mut p = Vec2::new(5.0, 5.0);
        let d0 = field.distance(p).unwrap();
        assert!(d0 > 55.0, "détour par le haut du mur : {d0}");
        for _ in 0..3000 {
            let dir = field.direction(p).unwrap();
            let next = p + dir * 0.1;
            // Glisse le long des murs comme les agents.
            p = if mesh.is_walkable(next) {
                next
            } else if mesh.is_walkable(Vec2::new(next.x, p.y)) {
                Vec2::new(next.x, p.y)
            } else if mesh.is_walkable(Vec2::new(p.x, next.y)) {
                Vec2::new(p.x, next.y)
            } else {
                p
            };
            if p.distance(field.goal()) < 0.5 {
                break;
            }
        }
        assert!(p.distance(field.goal()) < 0.5, "bloqué en {p}");
    }

    #[test]
    fn cache_shares_fields_respects_budget_and_resets_on_change() {
        let mut mesh = mesh();
        let mut cache = FlowCache::new(2);
        let mut budget = 1;
        let a = cache
            .get(&mesh, Vec2::new(35.0, 5.0), &mut budget)
            .unwrap()
            .unwrap();
        // Même cellule grossière : même champ, sans budget.
        let b = cache
            .get(&mesh, Vec2::new(35.2, 5.1), &mut budget)
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(
            cache
                .get(&mesh, Vec2::new(5.0, 35.0), &mut budget)
                .unwrap()
                .is_none()
        );
        let mut budget = 5;
        cache.get(&mesh, Vec2::new(5.0, 35.0), &mut budget).unwrap();
        cache
            .get(&mesh, Vec2::new(30.0, 35.0), &mut budget)
            .unwrap();
        assert_eq!(cache.len(), 2, "capacité respectée");
        mesh.update_obstacles([(9, Some(Footprint::rect(Vec2::new(30.0, 30.0), Vec2::ONE)))]);
        cache.get(&mesh, Vec2::new(35.0, 5.0), &mut budget).unwrap();
        assert_eq!(cache.len(), 1, "vidé après modification du navmesh");
        assert!(
            FlowField::build(&mesh, Vec2::new(90.0, 10.0)).is_err(),
            "but hors zone"
        );
    }
}
