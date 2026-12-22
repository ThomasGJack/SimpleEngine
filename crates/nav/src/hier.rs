//! Phase 102 : chemins hiérarchiques (HPA*) et cache de corridors partagés.
//!
//! - **Hiérarchie** : dans chaque tuile, les régions reliées entre elles forment une
//!   grappe ; deux grappes de tuiles voisines qui se touchent sont reliées. Un long trajet
//!   cherche d'abord sa suite de grappes (quelques centaines de nœuds au lieu de dizaines
//!   de milliers de régions), puis l'A* fin ne visite que les régions de ces grappes et de
//!   leurs voisines immédiates.
//! - **Cache de corridors** : le corridor (suite de régions) est cherché entre les centres
//!   de la cellule de départ et de celle d'arrivée ; il ne dépend donc que de ces deux
//!   cellules et de la version du navmesh. Il est gardé et partagé par tous les PNJ qui
//!   partent de la même cellule vers la même cellule (foules, PNJ bloqués qui redemandent) ;
//!   seul l'entonnoir, très peu coûteux, est refait avec les vrais points. Le résultat ne
//!   dépend jamais de l'ordre des demandes : déterministe, même calculé sur plusieurs fils.
//!
//! La hiérarchie est construite à la demande (première recherche longue) et jetée quand le
//! navmesh change ; le cache est vidé à chaque changement de version.

use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::Vec2;
use serde::Serialize;

use crate::{NavMesh, PolyId};

/// Taille par défaut du cache de corridors (couples départ → arrivée).
pub const DEFAULT_CORRIDOR_CACHE: usize = 8192;

/// Une grappe : régions reliées d'une même tuile.
#[derive(Debug, Clone)]
struct Cluster {
    center: Vec2,
    /// Grappes voisines et coût du passage (centre → portail → centre).
    edges: Vec<(u32, f32)>,
}

/// Graphe des grappes d'un navmesh (une version donnée).
#[derive(Debug, Clone)]
pub struct NavHierarchy {
    version: u64,
    cluster_of: HashMap<PolyId, u32>,
    clusters: Vec<Cluster>,
}

fn find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        let p = parent[x as usize];
        parent[x as usize] = parent[p as usize];
        x = p;
    }
    x
}

impl NavHierarchy {
    /// Construit le graphe des grappes du navmesh.
    #[must_use]
    pub fn build(mesh: &NavMesh) -> Self {
        let polys: Vec<PolyId> = mesh.polys().collect();
        let index: HashMap<PolyId, u32> = polys
            .iter()
            .enumerate()
            .map(|(i, p)| (*p, i as u32))
            .collect();
        // Union des régions voisines d'une même tuile.
        let mut parent: Vec<u32> = (0..polys.len() as u32).collect();
        for (i, &poly) in polys.iter().enumerate() {
            mesh.for_each_portal(poly, |next, _, _| {
                if next.tile() == poly.tile()
                    && let Some(&j) = index.get(&next)
                {
                    let (a, b) = (find(&mut parent, i as u32), find(&mut parent, j));
                    if a != b {
                        parent[a.max(b) as usize] = a.min(b);
                    }
                }
            });
        }
        // Numéros de grappe dans l'ordre des régions (déterministe).
        let mut root_to_cluster: HashMap<u32, u32> = HashMap::new();
        let mut cluster_of = HashMap::with_capacity(polys.len());
        let mut area: Vec<(Vec2, f32)> = Vec::new();
        for (i, &poly) in polys.iter().enumerate() {
            let root = find(&mut parent, i as u32);
            let next = root_to_cluster.len() as u32;
            let c = *root_to_cluster.entry(root).or_insert(next);
            if c as usize == area.len() {
                area.push((Vec2::ZERO, 0.0));
            }
            cluster_of.insert(poly, c);
            if let Some((min, max)) = mesh.rect_world(poly) {
                let a = (max - min).x * (max - min).y;
                area[c as usize].0 += (min + max) * 0.5 * a;
                area[c as usize].1 += a;
            }
        }
        let mut clusters: Vec<Cluster> = area
            .iter()
            .map(|(sum, a)| Cluster {
                center: if *a > 0.0 { *sum / *a } else { Vec2::ZERO },
                edges: Vec::new(),
            })
            .collect();
        // Liens entre grappes de tuiles différentes : meilleur portail.
        let mut best: HashMap<(u32, u32), f32> = HashMap::new();
        for &poly in &polys {
            let ca = cluster_of[&poly];
            mesh.for_each_portal(poly, |next, a, b| {
                let Some(&cb) = cluster_of.get(&next) else {
                    return;
                };
                if ca == cb {
                    return;
                }
                let mid = (a + b) * 0.5;
                let cost = clusters[ca as usize].center.distance(mid)
                    + mid.distance(clusters[cb as usize].center);
                let e = best.entry((ca, cb)).or_insert(f32::INFINITY);
                *e = e.min(cost);
            });
        }
        // Passages (échelles, sauts, ascenseurs) : ils relient aussi deux grappes d'une même
        // tuile, d'un étage à l'autre.
        for link in mesh.resolved_links() {
            let (Some(&ca), Some(&cb)) = (
                cluster_of.get(&link.from.poly),
                cluster_of.get(&link.to.poly),
            ) else {
                continue;
            };
            if ca == cb {
                continue;
            }
            let cost = clusters[ca as usize].center.distance(link.from.position)
                + link.def.cost
                + link.to.position.distance(clusters[cb as usize].center);
            let e = best.entry((ca, cb)).or_insert(f32::INFINITY);
            *e = e.min(cost);
        }
        let mut pairs: Vec<((u32, u32), f32)> = best.into_iter().collect();
        pairs.sort_by_key(|((a, b), _)| (*a, *b));
        for ((a, b), cost) in pairs {
            clusters[a as usize].edges.push((b, cost));
        }
        Self {
            version: mesh.version(),
            cluster_of,
            clusters,
        }
    }

    /// Version du navmesh décrite.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Nombre de grappes.
    #[must_use]
    pub fn cluster_count(&self) -> usize {
        self.clusters.len()
    }

    /// Grappe d'une région.
    #[must_use]
    pub fn cluster_of(&self, poly: PolyId) -> Option<u32> {
        self.cluster_of.get(&poly).copied()
    }

    /// Suite de grappes de `from` à `to` (A* sur le graphe des grappes), ou `None` si
    /// elles ne sont pas reliées.
    #[must_use]
    pub fn cluster_path(&self, from: u32, to: u32) -> Option<Vec<u32>> {
        let n = self.clusters.len();
        if from as usize >= n || to as usize >= n {
            return None;
        }
        let goal = self.clusters[to as usize].center;
        let mut g = vec![f32::INFINITY; n];
        let mut parent = vec![u32::MAX; n];
        let mut closed = vec![false; n];
        let mut open = BinaryHeap::new();
        g[from as usize] = 0.0;
        open.push(std::cmp::Reverse((
            self.clusters[from as usize].center.distance(goal).to_bits(),
            from,
        )));
        while let Some(std::cmp::Reverse((_, c))) = open.pop() {
            if closed[c as usize] {
                continue;
            }
            closed[c as usize] = true;
            if c == to {
                let mut path = vec![to];
                let mut cur = to;
                while parent[cur as usize] != u32::MAX {
                    cur = parent[cur as usize];
                    path.push(cur);
                }
                path.reverse();
                return Some(path);
            }
            for &(next, cost) in &self.clusters[c as usize].edges {
                let ng = g[c as usize] + cost;
                if !closed[next as usize] && ng < g[next as usize] {
                    g[next as usize] = ng;
                    parent[next as usize] = c;
                    let f = ng + self.clusters[next as usize].center.distance(goal);
                    open.push(std::cmp::Reverse((f.to_bits(), next)));
                }
            }
        }
        None
    }

    /// Grappes autorisées pour l'A* fin : le chemin de grappes et ses voisines directes.
    #[must_use]
    pub fn corridor_mask(&self, path: &[u32]) -> Vec<bool> {
        let mut mask = vec![false; self.clusters.len()];
        for &c in path {
            mask[c as usize] = true;
            for &(n, _) in &self.clusters[c as usize].edges {
                mask[n as usize] = true;
            }
        }
        mask
    }
}

/// Compteurs du cache de corridors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct PathCacheStats {
    /// Corridors en cache.
    pub entries: usize,
    /// Demandes servies par le cache.
    pub hits: u64,
    /// Corridors calculés.
    pub misses: u64,
    /// Recherches passées par la hiérarchie (trajets longs).
    pub hierarchical: u64,
    /// Constructions de la hiérarchie.
    pub hierarchy_builds: u64,
}

/// Corridor gardé : régions, ou échec (nombre d'expansions).
pub(crate) type Corridor = Result<Arc<CorridorPath>, usize>;

/// Suite de régions, et passages empruntés entre elles (phase 137).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CorridorPath {
    pub(crate) polys: Vec<PolyId>,
    /// `(i, passage)` : de la région `i` à la région `i + 1` par ce passage.
    pub(crate) links: Vec<(u32, u32)>,
}

/// Cache partagé (interne au navmesh, utilisable depuis plusieurs fils).
#[derive(Debug)]
pub(crate) struct CorridorCache {
    pub(crate) map: std::sync::Mutex<HashMap<(u64, u64), Corridor>>,
    pub(crate) hierarchy: std::sync::RwLock<Option<Arc<NavHierarchy>>>,
    pub(crate) capacity: AtomicU64,
    pub(crate) hits: AtomicU64,
    pub(crate) misses: AtomicU64,
    pub(crate) hierarchical: AtomicU64,
    pub(crate) builds: AtomicU64,
}

impl Default for CorridorCache {
    fn default() -> Self {
        Self {
            map: std::sync::Mutex::new(HashMap::new()),
            hierarchy: std::sync::RwLock::new(None),
            capacity: AtomicU64::new(DEFAULT_CORRIDOR_CACHE as u64),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            hierarchical: AtomicU64::new(0),
            builds: AtomicU64::new(0),
        }
    }
}

impl CorridorCache {
    pub(crate) fn get(&self, key: (u64, u64)) -> Option<Corridor> {
        let map = self
            .map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit = map.get(&key).cloned();
        if hit.is_some() {
            self.hits.fetch_add(1, Ordering::Relaxed);
        }
        hit
    }

    pub(crate) fn put(&self, key: (u64, u64), corridor: Corridor) {
        self.misses.fetch_add(1, Ordering::Relaxed);
        let capacity = self.capacity.load(Ordering::Relaxed) as usize;
        if capacity == 0 {
            return;
        }
        let mut map = self
            .map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if map.len() >= capacity {
            // Plein : on repart de zéro (simple, et le contenu n'influe jamais le résultat).
            map.clear();
        }
        map.insert(key, corridor);
    }

    /// Le navmesh a changé : tout est jeté.
    pub(crate) fn invalidate(&self) {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        *self
            .hierarchy
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    pub(crate) fn hierarchy(&self, mesh: &NavMesh) -> Arc<NavHierarchy> {
        if let Some(h) = self
            .hierarchy
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            && h.version() == mesh.version()
        {
            return h.clone();
        }
        let mut slot = self
            .hierarchy
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(h) = slot.as_ref()
            && h.version() == mesh.version()
        {
            return h.clone();
        }
        let h = Arc::new(NavHierarchy::build(mesh));
        self.builds.fetch_add(1, Ordering::Relaxed);
        *slot = Some(h.clone());
        h
    }

    pub(crate) fn stats(&self) -> PathCacheStats {
        PathCacheStats {
            entries: self
                .map
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            hierarchical: self.hierarchical.load(Ordering::Relaxed),
            hierarchy_builds: self.builds.load(Ordering::Relaxed),
        }
    }
}
