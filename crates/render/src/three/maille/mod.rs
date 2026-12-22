//! Phase 72 — Maille : géométrie virtualisée.
//!
//! Un modèle est découpé une fois pour toutes (à l'import du `.glb`) en **clusters** d'au plus
//! [`CLUSTER_TRIANGLES`] triangles, rangés dans une hiérarchie de niveaux :
//!
//! - niveau 0 : le maillage d'origine ;
//! - niveau `L` : le maillage simplifié par regroupement de sommets sur une grille **globale**
//!   de pas `q_L` (doublé à chaque niveau). Deux régions voisines d'un même niveau partagent donc
//!   exactement les mêmes sommets : pas de fissure entre elles ;
//! - l'espace est découpé en cellules de côté `c_L = c_0 × 2^L` ; un **nœud** = les triangles
//!   d'un niveau dont le centre tombe dans une cellule. Les 8 cellules filles d'une cellule sont
//!   ses enfants.
//!
//! Chaque nœud porte une erreur géométrique (`q_L`, nulle au niveau 0) et une sphère qui englobe
//! ses triangles **et** les sphères de ses enfants. L'erreur projetée à l'écran
//! (`erreur × facteur / (distance − rayon)`) est donc toujours plus grande pour un parent que
//! pour ses enfants : la coupe « dessiner le nœud si son erreur projetée ≤ seuil et celle de son
//! parent > seuil » est unique, sans trou ni recouvrement, et se calcule nœud par nœud sur le
//! GPU sans connaître les voisins (LOD continu). Avec un seuil d'un pixel, une transition change
//! la surface de moins d'un pixel : pas de saut visible.
//!
//! Les niveaux sont rangés du plus grossier au plus fin dans les tampons : le streaming garde un
//! préfixe (niveaux ≥ `resident_level`) et ajoute ou retire des niveaux fins selon la distance
//! des occurrences (voir [`MailleMesh::needed_level`]).

mod gpu;
mod hzb;
mod proxy;
mod sylve;

use std::collections::HashMap;

use glam::{IVec3, Vec3};

pub use gpu::{
    MailleInstance, MailleModelId, MailleRenderer, MailleSettings, MailleStats, MailleView,
};
pub(crate) use proxy::NearInstance;
pub use sylve::{TreeSettings, tree_mesh};

use super::massive::{LodMesh, LodVertex};
use crate::ModelData;

/// Triangles au plus par cluster (un groupe de travail de rastérisation logicielle).
pub const CLUSTER_TRIANGLES: usize = 128;
/// Triangles visés par cellule feuille (2 clusters en moyenne).
const LEAF_TRIANGLES: usize = 256;
/// Niveaux au plus.
pub const MAX_LEVELS: usize = 16;
/// Rapport entre le côté d'une cellule et le pas de la grille de simplification.
const CELL_PER_STEP: f32 = 12.0;
/// Erreur d'un niveau rapportée au pas de sa grille : un sommet rejoint le centre de sa case,
/// à une demi-case en moyenne.
const ERROR_PER_STEP: f32 = 0.5;
/// Longueur des jupes (en erreurs du niveau) sous les bords des nœuds simplifiés.
const SKIRT_PER_ERROR: f32 = 4.0;
/// Distance minimale utilisée par l'erreur projetée (mètres).
pub const NEAR_LIMIT: f32 = 0.05;

/// Nœud de la hiérarchie (une cellule d'un niveau).
#[derive(Debug, Clone, PartialEq)]
pub struct MailleNode {
    /// Niveau (0 = maillage complet).
    pub level: u32,
    /// Centre de la sphère englobante (repère du modèle).
    pub center: Vec3,
    /// Rayon de la sphère (englobe aussi les enfants).
    pub radius: f32,
    /// Erreur géométrique en mètres (0 au niveau 0).
    pub error: f32,
    /// Premier enfant dans [`MailleMesh::nodes`] (enfants contigus).
    pub first_child: u32,
    /// Nombre d'enfants.
    pub child_count: u32,
    /// Premier cluster dans [`MailleMesh::clusters`].
    pub first_cluster: u32,
    /// Nombre de clusters (0 si la cellule a disparu à ce niveau).
    pub cluster_count: u32,
}

/// Cluster : au plus [`CLUSTER_TRIANGLES`] triangles voisins d'un même nœud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MailleCluster {
    /// Centre de la sphère englobante (repère du modèle).
    pub center: Vec3,
    /// Rayon.
    pub radius: f32,
    /// Premier indice dans [`MailleMesh::indices`].
    pub first_index: u32,
    /// Nombre de triangles.
    pub triangles: u32,
    /// Niveau du nœud.
    pub level: u32,
}

/// Données d'un niveau dans les tampons communs (niveaux rangés du plus grossier au plus fin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MailleLevel {
    /// Triangles du niveau.
    pub triangles: usize,
    /// Fin (exclue) des sommets de ce niveau et des niveaux plus grossiers.
    pub vertex_end: usize,
    /// Fin (exclue) des indices de ce niveau et des niveaux plus grossiers.
    pub index_end: usize,
    /// Erreur géométrique (mètres, repère du modèle ; 0 au niveau 0).
    pub error: f32,
}

/// Modèle découpé pour Maille (voir le module).
#[derive(Debug, Clone, PartialEq)]
pub struct MailleMesh {
    /// Origine (fichier), pour les messages.
    pub origin: String,
    /// Sommets de tous les niveaux, du plus grossier au plus fin.
    pub vertices: Vec<LodVertex>,
    /// Indices absolus, rangés cluster par cluster, du niveau le plus grossier au plus fin.
    pub indices: Vec<u32>,
    /// Nœuds : les racines (niveau le plus haut) d'abord, puis enfants contigus.
    pub nodes: Vec<MailleNode>,
    /// Nombre de racines (`nodes[..roots]`).
    pub roots: u32,
    /// Clusters.
    pub clusters: Vec<MailleCluster>,
    /// Niveaux, indexés par numéro de niveau (0 = complet).
    pub levels: Vec<MailleLevel>,
    /// Sphère englobante du modèle (centre, rayon).
    pub bounds: (Vec3, f32),
    /// Côté d'une cellule feuille.
    pub leaf_cell: f32,
}

/// Erreur projetée en pixels d'une erreur géométrique `error` portée par la sphère
/// (`center`, `radius`) vue depuis `camera` ; `pixels_per_radian` = hauteur de l'écran /
/// (2 tan(fov/2)). Même formule que le shader.
#[must_use]
pub fn projected_error(
    error: f32,
    center: Vec3,
    radius: f32,
    camera: Vec3,
    pixels_per_radian: f32,
    near: f32,
) -> f32 {
    let d = (center.distance(camera) - radius).max(near);
    error * pixels_per_radian / d
}

impl MailleMesh {
    /// Découpe `model` (import automatique `.glb` → Maille). `None` si le modèle est vide.
    #[must_use]
    pub fn build(model: &ModelData) -> Option<Self> {
        Self::from_lod_mesh(&LodMesh::from_model(model), &model.origin)
    }

    /// Découpe un maillage à couleurs par sommet.
    #[must_use]
    pub fn from_lod_mesh(base: &LodMesh, origin: &str) -> Option<Self> {
        Self::cut(base, origin, false)
    }

    /// Phase 73 : comme [`Self::from_lod_mesh`], avec un niveau « volume » tout en haut : une
    /// enveloppe de 8 triangles (bipyramide aux couleurs moyennes du haut et du bas) qui
    /// représente l'objet entier au loin. Une forêt d'un million d'arbres coûte alors 8
    /// triangles par arbre lointain.
    #[must_use]
    pub fn from_lod_mesh_with_volume(base: &LodMesh, origin: &str) -> Option<Self> {
        Self::cut(base, origin, true)
    }

    fn cut(base: &LodMesh, origin: &str, volume: bool) -> Option<Self> {
        let (min, max) = base.bounds()?;
        if base.triangle_count() == 0 {
            return None;
        }
        let extent = (max - min).max_element().max(1e-3);
        let origin_point = min - Vec3::splat(extent * 1e-3);
        let leaf_cell = leaf_cell_size(base, origin_point, extent);

        // Maillage de chaque niveau (niveau 0 = complet, puis grille de plus en plus grossière).
        let mut meshes = vec![base.clone()];
        let mut errors = vec![0.0f32];
        while meshes.len() < MAX_LEVELS {
            let level = meshes.len();
            let prev = meshes.last().map_or(0, LodMesh::triangle_count);
            let cell = leaf_cell * (1u32 << level) as f32;
            if prev <= CLUSTER_TRIANGLES / 2 || cell > extent * 8.0 {
                break;
            }
            let step = cell / CELL_PER_STEP;
            let simplified = simplify_on_grid(base, origin_point, step);
            let count = simplified.triangle_count();
            if count == 0 || count * 10 > prev * 9 {
                // Plus rien à gagner (couleurs ou normales trop variées) : on s'arrête là.
                if count == 0 || level > 1 {
                    break;
                }
            }
            meshes.push(simplified);
            errors.push(step * ERROR_PER_STEP);
        }
        if volume {
            let error =
                (errors.last().copied().unwrap_or(0.0) * 2.0).max((max - min).length() * 0.25);
            meshes.push(volume_mesh(base, (min, max)));
            errors.push(error);
        }
        let top = meshes.len() - 1;
        let volume_level = volume.then_some(top);
        // Cellule parente : la moitié (octree), sauf sous le volume qui n'a qu'une cellule.
        let parent_of = |child_level: usize, key: IVec3| {
            if Some(child_level + 1) == volume_level {
                IVec3::ZERO
            } else {
                key.div_euclid(IVec3::splat(2))
            }
        };

        // Cellules de chaque niveau : celles qui ont des triangles + parents des cellules filles.
        let mut cells: Vec<HashMap<IVec3, Vec<u32>>> = Vec::with_capacity(meshes.len());
        for (level, mesh) in meshes.iter_mut().enumerate() {
            let cell = leaf_cell * (1u32 << level) as f32;
            let mut map: HashMap<IVec3, Vec<u32>> = HashMap::new();
            let mut tri_cell = Vec::with_capacity(mesh.triangle_count());
            for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
                let c = centroid(mesh, tri);
                let key = if Some(level) == volume_level {
                    IVec3::ZERO
                } else {
                    ((c - origin_point) / cell).floor().as_ivec3()
                };
                map.entry(key).or_default().push(t as u32);
                tri_cell.push(key);
            }
            if level > 0 && Some(level) != volume_level {
                add_skirts(mesh, &tri_cell, &mut map, errors[level] * SKIRT_PER_ERROR);
            }
            if let Some(children) = cells.last() {
                for key in children.keys() {
                    map.entry(parent_of(level - 1, *key)).or_default();
                }
            }
            cells.push(map);
        }

        // Sphères de bas en haut (un parent englobe ses enfants).
        let mut spheres: Vec<HashMap<IVec3, (Vec3, f32)>> = vec![HashMap::new(); meshes.len()];
        for level in 0..meshes.len() {
            let mesh = &meshes[level];
            let mut current: HashMap<IVec3, (Vec3, f32)> = HashMap::new();
            for (key, tris) in &cells[level] {
                let mut lo = Vec3::splat(f32::MAX);
                let mut hi = Vec3::splat(f32::MIN);
                for &t in tris {
                    for k in 0..3 {
                        let p = Vec3::from(
                            mesh.vertices[mesh.indices[t as usize * 3 + k] as usize].position,
                        );
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
                let own = (!tris.is_empty()).then(|| ((lo + hi) * 0.5, (hi - lo).length() * 0.5));
                current.insert(*key, own.unwrap_or((Vec3::NAN, -1.0)));
            }
            if level > 0 {
                for (child, sphere) in &spheres[level - 1] {
                    let parent = parent_of(level - 1, *child);
                    if let Some(s) = current.get_mut(&parent) {
                        *s = enclose(*s, *sphere);
                    }
                }
            }
            spheres[level] = current;
        }

        // Ordre des nœuds : racines puis enfants contigus (parcours en largeur).
        let mut children_of: Vec<HashMap<IVec3, Vec<IVec3>>> = vec![HashMap::new(); meshes.len()];
        for level in 1..meshes.len() {
            for key in cells[level - 1].keys() {
                children_of[level]
                    .entry(parent_of(level - 1, *key))
                    .or_default()
                    .push(*key);
            }
            for list in children_of[level].values_mut() {
                list.sort_unstable_by_key(|k| (k.x, k.y, k.z));
            }
        }
        let mut order: Vec<(usize, IVec3)> = {
            let mut roots: Vec<IVec3> = cells[top].keys().copied().collect();
            roots.sort_unstable_by_key(|k| (k.x, k.y, k.z));
            roots.into_iter().map(|k| (top, k)).collect()
        };
        let roots = order.len() as u32;
        let mut cursor = 0;
        while cursor < order.len() {
            let (level, key) = order[cursor];
            if level > 0
                && let Some(list) = children_of[level].get(&key)
            {
                order.extend(list.iter().map(|k| (level - 1, *k)));
            }
            cursor += 1;
        }

        // Sommets par niveau (du plus grossier au plus fin), clusters, indices.
        let mut vertex_base = vec![0u32; meshes.len()];
        let mut vertices = Vec::new();
        let mut levels = vec![
            MailleLevel {
                triangles: 0,
                vertex_end: 0,
                index_end: 0,
                error: 0.0,
            };
            meshes.len()
        ];
        for level in (0..meshes.len()).rev() {
            vertex_base[level] = vertices.len() as u32;
            vertices.extend_from_slice(&meshes[level].vertices);
            levels[level].triangles = meshes[level].triangle_count();
            levels[level].vertex_end = vertices.len();
            levels[level].error = errors[level];
        }
        // Les nœuds sont déjà rangés par niveau décroissant (largeur d'abord) : les indices
        // suivent le même ordre, donc chaque niveau forme un préfixe avec les plus grossiers.
        let mut index_of: HashMap<(usize, IVec3), u32> = HashMap::new();
        for (i, entry) in order.iter().enumerate() {
            index_of.insert(*entry, i as u32);
        }
        let mut nodes = Vec::with_capacity(order.len());
        let mut clusters = Vec::new();
        let mut indices = Vec::with_capacity(meshes.iter().map(|m| m.indices.len()).sum());
        for &(level, key) in &order {
            let mesh = &meshes[level];
            let (center, radius) = spheres[level][&key];
            let mut tris = cells[level][&key].clone();
            // Triangles voisins dans un même cluster : tri par code de Morton du centre.
            let cell = leaf_cell * (1u32 << level) as f32;
            let corner = origin_point + key.as_vec3() * cell;
            tris.sort_by_cached_key(|&t| {
                let tri = &mesh.indices[t as usize * 3..t as usize * 3 + 3];
                let c = (centroid(mesh, &[tri[0], tri[1], tri[2]]) - corner) / cell;
                morton(c)
            });
            let first_cluster = clusters.len() as u32;
            for chunk in tris.chunks(CLUSTER_TRIANGLES) {
                let first_index = indices.len() as u32;
                let mut lo = Vec3::splat(f32::MAX);
                let mut hi = Vec3::splat(f32::MIN);
                for &t in chunk {
                    for k in 0..3 {
                        let v = mesh.indices[t as usize * 3 + k];
                        let p = Vec3::from(mesh.vertices[v as usize].position);
                        lo = lo.min(p);
                        hi = hi.max(p);
                        indices.push(vertex_base[level] + v);
                    }
                }
                clusters.push(MailleCluster {
                    center: (lo + hi) * 0.5,
                    radius: (hi - lo).length() * 0.5,
                    first_index,
                    triangles: chunk.len() as u32,
                    level: level as u32,
                });
            }
            let (first_child, child_count) = if level > 0 {
                children_of[level].get(&key).map_or((0, 0), |list| {
                    (index_of[&(level - 1, list[0])], list.len() as u32)
                })
            } else {
                (0, 0)
            };
            nodes.push(MailleNode {
                level: level as u32,
                center,
                radius,
                error: errors[level],
                first_child,
                child_count,
                first_cluster,
                cluster_count: clusters.len() as u32 - first_cluster,
            });
            levels[level].index_end = indices.len();
        }
        let bounds = ((min + max) * 0.5, ((max - min).length() * 0.5).max(1e-3));
        Some(Self {
            origin: origin.to_string(),
            vertices,
            indices,
            nodes,
            roots,
            clusters,
            levels,
            bounds,
            leaf_cell,
        })
    }

    /// Niveau le plus haut (racines).
    #[must_use]
    pub fn top_level(&self) -> u32 {
        self.levels.len().saturating_sub(1) as u32
    }

    /// Triangles du maillage complet.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.levels.first().map_or(0, |l| l.triangles)
    }

    /// Niveau le plus fin dont une occurrence à `distance` (centre du modèle, échelle
    /// `scale`) peut avoir besoin pour un seuil de `threshold` pixels. Sert au streaming.
    #[must_use]
    pub fn needed_level(
        &self,
        distance: f32,
        scale: f32,
        pixels_per_radian: f32,
        threshold: f32,
        near: f32,
    ) -> u32 {
        let d = (distance - self.bounds.1 * scale).max(near);
        // Le niveau le plus grossier assez précis pour l'occurrence la plus proche : la coupe
        // n'ira jamais plus fin.
        (1..self.levels.len() as u32)
            .rev()
            .find(|&level| self.level_error(level) * scale * pixels_per_radian / d <= threshold)
            .unwrap_or(0)
    }

    /// Erreur géométrique d'un niveau (mètres, repère du modèle).
    #[must_use]
    pub fn level_error(&self, level: u32) -> f32 {
        self.levels.get(level as usize).map_or(0.0, |l| l.error)
    }

    /// Coupe de la hiérarchie (référence CPU du parcours GPU, sans culling de vue) : nœuds
    /// dessinés pour une occurrence `(position, scale)` vue de `camera`.
    #[must_use]
    pub fn select_nodes(
        &self,
        (position, scale): (Vec3, f32),
        camera: Vec3,
        pixels_per_radian: f32,
        threshold: f32,
        resident_level: u32,
    ) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> = (0..self.roots).collect();
        while let Some(i) = stack.pop() {
            let node = &self.nodes[i as usize];
            let err = projected_error(
                node.error * scale,
                position + node.center * scale,
                node.radius * scale,
                camera,
                pixels_per_radian,
                NEAR_LIMIT,
            );
            if node.level <= resident_level || err <= threshold || node.child_count == 0 {
                out.push(i);
            } else {
                stack.extend(node.first_child..node.first_child + node.child_count);
            }
        }
        out.sort_unstable();
        out
    }

    /// Clusters de la coupe ([`Self::select_nodes`]).
    #[must_use]
    pub fn select(
        &self,
        instance: (Vec3, f32),
        camera: Vec3,
        pixels_per_radian: f32,
        threshold: f32,
        resident_level: u32,
    ) -> Vec<u32> {
        self.select_nodes(
            instance,
            camera,
            pixels_per_radian,
            threshold,
            resident_level,
        )
        .into_iter()
        .flat_map(|i| {
            let n = &self.nodes[i as usize];
            n.first_cluster..n.first_cluster + n.cluster_count
        })
        .collect()
    }
}

/// Jupes : sous chaque arête qu'un nœud partage avec une autre cellule, une bande de deux
/// triangles descend de `length` vers l'intérieur (le long de la normale). Là où deux nœuds de
/// niveaux différents se touchent, leurs bords ne coïncident pas exactement (écart ≤ erreur) :
/// la jupe bouche la fente, de la couleur de la surface, au lieu de laisser voir le fond.
fn add_skirts(
    mesh: &mut LodMesh,
    tri_cell: &[IVec3],
    cells: &mut HashMap<IVec3, Vec<u32>>,
    length: f32,
) {
    let mut edges: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            edges
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push(t as u32);
        }
    }
    let mut lowered: HashMap<u32, u32> = HashMap::new();
    let triangles = mesh.triangle_count();
    for t in 0..triangles {
        let tri = [
            mesh.indices[t * 3],
            mesh.indices[t * 3 + 1],
            mesh.indices[t * 3 + 2],
        ];
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let border = edges[&(a.min(b), a.max(b))]
                .iter()
                .any(|&o| tri_cell[o as usize] != tri_cell[t]);
            if !border {
                continue;
            }
            let mut low = |v: u32, mesh: &mut LodMesh| {
                *lowered.entry(v).or_insert_with(|| {
                    let src = mesh.vertices[v as usize];
                    let p = Vec3::from(src.position) - Vec3::from(src.normal) * length;
                    mesh.vertices.push(LodVertex {
                        position: p.to_array(),
                        ..src
                    });
                    (mesh.vertices.len() - 1) as u32
                })
            };
            let (la, lb) = (low(a, mesh), low(b, mesh));
            // Tournées vers la fente (hors du triangle d'origine).
            let first = (mesh.indices.len() / 3) as u32;
            mesh.indices.extend([b, a, la, b, la, lb]);
            let list = cells.entry(tri_cell[t]).or_default();
            list.extend([first, first + 1]);
        }
    }
}

/// Enveloppe « volume » : bipyramide à 6 sommets ajustée à la boîte, couleur moyenne des
/// sommets du haut (feuillage) en haut et au milieu, du bas (tronc) en bas.
fn volume_mesh(base: &LodMesh, (min, max): (Vec3, Vec3)) -> LodMesh {
    let mid_y = min.y + (max.y - min.y) * 0.45;
    let average = |upper: bool| {
        let mut sum = [0u64; 4];
        let mut n = 0u64;
        for v in &base.vertices {
            if (v.position[1] >= mid_y) == upper {
                for k in 0..4 {
                    sum[k] += u64::from(v.color[k]);
                }
                n += 1;
            }
        }
        if n == 0 {
            [150, 150, 150, 255]
        } else {
            sum.map(|x| (x / n) as u8)
        }
    };
    let (top_color, bottom_color) = (average(true), average(false));
    let c = (min + max) * 0.5;
    let h = (max - min) * 0.5;
    let ring_y = min.y + (max.y - min.y) * 0.6;
    let ring = [
        Vec3::new(c.x + h.x, ring_y, c.z),
        Vec3::new(c.x, ring_y, c.z + h.z),
        Vec3::new(c.x - h.x, ring_y, c.z),
        Vec3::new(c.x, ring_y, c.z - h.z),
    ];
    let mut vertices: Vec<LodVertex> = ring
        .iter()
        .map(|p| LodVertex {
            position: p.to_array(),
            normal: (*p - Vec3::new(c.x, ring_y, c.z))
                .normalize_or(Vec3::X)
                .to_array(),
            color: top_color,
        })
        .collect();
    vertices.push(LodVertex {
        position: [c.x, max.y, c.z],
        normal: [0.0, 1.0, 0.0],
        color: top_color,
    });
    vertices.push(LodVertex {
        position: [c.x, min.y, c.z],
        normal: [0.0, -1.0, 0.0],
        color: bottom_color,
    });
    let mut indices = Vec::new();
    for k in 0..4u32 {
        let next = (k + 1) % 4;
        indices.extend([k, next, 4]);
        indices.extend([next, k, 5]);
    }
    LodMesh { vertices, indices }
}

/// Côté des cellules feuilles : divisé par 2 jusqu'à ~[`LEAF_TRIANGLES`] triangles par cellule
/// occupée.
fn leaf_cell_size(base: &LodMesh, origin: Vec3, extent: f32) -> f32 {
    let total = base.triangle_count();
    let centroids: Vec<Vec3> = base
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .step_by((total / 200_000).max(1))
        .map(|tri| centroid(base, tri))
        .collect();
    let sampled = centroids.len().max(1);
    let mut cell = extent;
    for _ in 0..20 {
        let mut occupied = std::collections::HashSet::new();
        for c in &centroids {
            occupied.insert(((*c - origin) / cell).floor().as_ivec3());
        }
        let per_cell =
            sampled as f32 / occupied.len().max(1) as f32 * (total as f32 / sampled as f32);
        if per_cell <= LEAF_TRIANGLES as f32 {
            break;
        }
        cell *= 0.5;
    }
    cell
}

fn centroid(mesh: &LodMesh, tri: &[u32; 3]) -> Vec3 {
    (Vec3::from(mesh.vertices[tri[0] as usize].position)
        + Vec3::from(mesh.vertices[tri[1] as usize].position)
        + Vec3::from(mesh.vertices[tri[2] as usize].position))
        / 3.0
}

/// Plus petite sphère (approchée) englobant deux sphères ; un rayon négatif = sphère vide.
fn enclose(a: (Vec3, f32), b: (Vec3, f32)) -> (Vec3, f32) {
    if a.1 < 0.0 {
        return b;
    }
    if b.1 < 0.0 {
        return a;
    }
    let d = a.0.distance(b.0);
    if d + b.1 <= a.1 {
        return a;
    }
    if d + a.1 <= b.1 {
        return b;
    }
    let r = (d + a.1 + b.1) * 0.5;
    let dir = (b.0 - a.0) / d.max(1e-9);
    // Petite marge : les flottants ne doivent pas casser l'emboîtement.
    (a.0 + dir * (r - a.1), r * 1.0001)
}

/// Code de Morton 3 × 10 bits d'un point de [0, 1]³.
fn morton(p: Vec3) -> u32 {
    fn spread(v: u32) -> u32 {
        let mut x = v & 0x3ff;
        x = (x | (x << 16)) & 0x0300_00ff;
        x = (x | (x << 8)) & 0x0300_f00f;
        x = (x | (x << 4)) & 0x030c_30c3;
        (x | (x << 2)) & 0x0924_9249
    }
    let q = (p.clamp(Vec3::ZERO, Vec3::ONE) * 1023.0).as_uvec3();
    spread(q.x) | (spread(q.y) << 1) | (spread(q.z) << 2)
}

/// Simplification par regroupement de sommets sur une grille globale de pas `step` (même
/// origine pour tout le modèle : deux régions voisines obtiennent les mêmes sommets).
fn simplify_on_grid(base: &LodMesh, origin: Vec3, step: f32) -> LodMesh {
    // Sans classe de normale (contrairement à la phase 21) : l'erreur est bornée par le pas
    // de la grille, et séparer les normales empêcherait la réduction sur une surface bosselée.
    let mut ids: HashMap<(IVec3, [u8; 4]), u32> = HashMap::new();
    let mut sums: Vec<(Vec3, Vec3, u32, [u8; 4])> = Vec::new();
    let remap: Vec<u32> = base
        .vertices
        .iter()
        .map(|v| {
            let key = (
                ((Vec3::from(v.position) - origin) / step)
                    .floor()
                    .as_ivec3(),
                v.color,
            );
            let id = *ids.entry(key).or_insert_with(|| {
                sums.push((Vec3::ZERO, Vec3::ZERO, 0, v.color));
                (sums.len() - 1) as u32
            });
            let s = &mut sums[id as usize];
            s.0 += Vec3::from(v.position);
            s.1 += Vec3::from(v.normal);
            s.2 += 1;
            id
        })
        .collect();
    let vertices = sums
        .iter()
        .map(|(p, n, count, color)| LodVertex {
            position: (*p / (*count).max(1) as f32).to_array(),
            normal: n.normalize_or(Vec3::Y).to_array(),
            color: *color,
        })
        .collect();
    let mut indices = Vec::with_capacity(base.indices.len() / 2);
    let mut seen = std::collections::HashSet::new();
    for tri in base.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| remap[i as usize]);
        if a == b || b == c || a == c {
            continue;
        }
        let mut key = [a, b, c];
        key.sort_unstable();
        if seen.insert(key) {
            indices.extend([a, b, c]);
        }
    }
    LodMesh { vertices, indices }
}

/// Sphère bosselée très détaillée (`subdivisions` → 20 × 4^n triangles), pour les tests et
/// les bancs d'essai de Maille.
#[must_use]
pub fn rock_mesh(subdivisions: u32, seed: u32) -> LodMesh {
    let t = (1.0 + 5.0f32.sqrt()) * 0.5;
    let mut positions: Vec<Vec3> = [
        (-1.0, t, 0.0),
        (1.0, t, 0.0),
        (-1.0, -t, 0.0),
        (1.0, -t, 0.0),
        (0.0, -1.0, t),
        (0.0, 1.0, t),
        (0.0, -1.0, -t),
        (0.0, 1.0, -t),
        (t, 0.0, -1.0),
        (t, 0.0, 1.0),
        (-t, 0.0, -1.0),
        (-t, 0.0, 1.0),
    ]
    .iter()
    .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
    .collect();
    let mut tris: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..subdivisions {
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let mut next = Vec::with_capacity(tris.len() * 4);
        let mut midpoint = |a: u32, b: u32, positions: &mut Vec<Vec3>| {
            let key = (a.min(b), a.max(b));
            *mid.entry(key).or_insert_with(|| {
                positions.push(((positions[a as usize] + positions[b as usize]) * 0.5).normalize());
                (positions.len() - 1) as u32
            })
        };
        for [a, b, c] in tris {
            let ab = midpoint(a, b, &mut positions);
            let bc = midpoint(b, c, &mut positions);
            let ca = midpoint(c, a, &mut positions);
            next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        tris = next;
    }
    // Relief : somme de quelques ondes (déterministe selon la graine).
    let s = seed as f32 * 0.731;
    let bump = |p: Vec3| {
        1.0 + 0.12 * (p.x * 3.1 + s).sin() * (p.y * 2.7 - s).cos()
            + 0.05 * (p.z * 9.3 + p.x * 4.1 + s).sin()
            + 0.02 * (p.y * 23.0 + p.z * 17.0).sin()
    };
    let displaced: Vec<Vec3> = positions.iter().map(|p| *p * bump(*p)).collect();
    let mut normals = vec![Vec3::ZERO; displaced.len()];
    for [a, b, c] in &tris {
        let n = (displaced[*b as usize] - displaced[*a as usize])
            .cross(displaced[*c as usize] - displaced[*a as usize]);
        for i in [a, b, c] {
            normals[*i as usize] += n;
        }
    }
    LodMesh {
        vertices: displaced
            .iter()
            .zip(&normals)
            .map(|(p, n)| LodVertex {
                position: p.to_array(),
                normal: n.normalize_or(Vec3::Y).to_array(),
                color: [150, 138, 120, 255],
            })
            .collect(),
        indices: tris.into_iter().flatten().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rock() -> MailleMesh {
        MailleMesh::from_lod_mesh(&rock_mesh(6, 1), "rocher").unwrap()
    }

    #[test]
    fn clusters_cover_every_level_once() {
        let m = rock();
        assert_eq!(m.triangle_count(), 20 * 4usize.pow(6));
        assert!(m.levels.len() >= 4, "niveaux : {}", m.levels.len());
        for level in 0..m.levels.len() as u32 {
            let tris: usize = m
                .clusters
                .iter()
                .filter(|c| c.level == level)
                .map(|c| c.triangles as usize)
                .sum();
            assert_eq!(tris, m.levels[level as usize].triangles, "niveau {level}");
        }
        assert!(
            m.clusters
                .iter()
                .all(|c| c.triangles as usize <= CLUSTER_TRIANGLES)
        );
        // Les niveaux grossiers ont nettement moins de triangles (le niveau 1 gagne ses jupes).
        for w in m.levels[1..].windows(2) {
            assert!(w[1].triangles * 2 < w[0].triangles, "{:?}", m.levels);
        }
        // Préfixes : chaque niveau finit après les plus grossiers.
        for w in m.levels.windows(2) {
            assert!(w[0].index_end > w[1].index_end);
            assert!(w[0].vertex_end > w[1].vertex_end);
        }
    }

    #[test]
    fn parents_enclose_children_and_errors_grow() {
        let m = rock();
        for node in &m.nodes {
            for c in node.first_child..node.first_child + node.child_count {
                let child = &m.nodes[c as usize];
                assert_eq!(child.level + 1, node.level);
                assert!(child.error < node.error);
                assert!(
                    node.center.distance(child.center) + child.radius <= node.radius * 1.001,
                    "sphère non emboîtée"
                );
            }
        }
        assert!(
            m.nodes[..m.roots as usize]
                .iter()
                .all(|n| n.level == m.top_level())
        );
    }

    #[test]
    fn cut_has_no_hole_and_gets_coarser_with_distance() {
        let m = rock();
        let ppr = 1080.0 / (2.0 * (0.5f32).tan());
        let tris = |d: f32| -> usize {
            m.select((Vec3::ZERO, 1.0), Vec3::new(0.0, 0.0, d), ppr, 1.0, 0)
                .iter()
                .map(|&c| m.clusters[c as usize].triangles as usize)
                .sum()
        };
        let near = tris(2.0);
        let mid = tris(60.0);
        let far = tris(400.0);
        assert!(near > mid && mid > far, "{near} {mid} {far}");
        assert!(far <= m.levels[m.levels.len() - 2].triangles);
        // Ni trou ni recouvrement : chaque feuille a exactement un nœud de la coupe sur son
        // chemin vers la racine.
        for d in [2.0, 20.0, 400.0] {
            let cut = m.select_nodes((Vec3::ZERO, 1.0), Vec3::new(0.0, 0.0, d), ppr, 1.0, 0);
            let selected: std::collections::HashSet<u32> = cut.into_iter().collect();
            let mut parent = vec![u32::MAX; m.nodes.len()];
            for (i, n) in m.nodes.iter().enumerate() {
                for c in n.first_child..n.first_child + n.child_count {
                    parent[c as usize] = i as u32;
                }
            }
            for (i, n) in m.nodes.iter().enumerate() {
                if n.level != 0 {
                    continue;
                }
                let mut hits = 0;
                let mut cur = i as u32;
                while cur != u32::MAX {
                    hits += u32::from(selected.contains(&cur));
                    cur = parent[cur as usize];
                }
                assert_eq!(hits, 1, "feuille {i} à {d} m");
            }
        }
    }

    #[test]
    fn streaming_level_follows_distance() {
        let m = rock();
        let ppr = 1000.0;
        let near = m.needed_level(1.5, 1.0, ppr, 1.0, 0.05);
        let far = m.needed_level(500.0, 1.0, ppr, 1.0, 0.05);
        assert_eq!(near, 0);
        assert!(far > near);
        // Résident jusqu'au niveau 2 : rien de plus fin n'est sélectionné.
        let cut = m.select((Vec3::ZERO, 1.0), Vec3::new(0.0, 0.0, 1.5), ppr, 1.0, 2);
        assert!(cut.iter().all(|&c| m.clusters[c as usize].level >= 2));
    }

    #[test]
    fn imports_a_glb_model() {
        let tree = ModelData::broadleaf_tree();
        let m = MailleMesh::build(&tree).unwrap();
        assert!(m.triangle_count() > 100);
        assert!(m.roots >= 1);
    }
}
