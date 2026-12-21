//! Phase 73 — Maille vue par Lueur et par le ray tracing : un modèle Maille n'a pas de maillage
//! classique, on lui prépare donc un **double** simplifié. Le champ de distance entre dans la
//! scène de Lueur (la forêt bloque et renvoie la lumière) ; le maillage grossier devient une
//! BLAS quand le GPU a du ray tracing (rayons de Lueur, ombres, reflets).
//!
//! Seules les occurrences proches de la caméra sont transmises ([`NearCache`]) : une forêt d'un
//! million d'arbres n'en donne que quelques milliers.

use std::collections::HashMap;

use glam::{IVec3, Mat4, Vec3};

use super::super::lueur::MeshField;
use super::super::model::Vertex3d;
use super::{MailleInstance, MailleMesh};

/// Triangles au plus du maillage grossier envoyé au ray tracing.
const PROXY_TRIANGLES: usize = 8192;
/// Triangles au plus du niveau lu pour le champ de distance.
const FIELD_TRIANGLES: usize = 200_000;
/// Surface (en faces de voxel) sous laquelle un voxel de feuillage reste vide : la lumière
/// passe entre les feuilles isolées.
const FOLIAGE_MIN_AREA: f32 = 0.35;
/// Case (m) de la recherche des occurrences proches : la liste ne change pas entre deux cases.
const NEAR_CELL: f32 = 8.0;
/// Case (m) de la grille des modèles à beaucoup d'occurrences.
const GRID_CELL: f32 = 32.0;
/// Occurrences à partir desquelles la grille sert.
const GRID_MIN: usize = 4096;
/// Occurrences proches transmises au plus (les plus proches d'abord).
const NEAR_MAX: usize = 16_384;

/// Double d'un modèle Maille (repère du modèle).
pub(crate) struct MailleProxy {
    /// Champ de distance pour Lueur.
    pub field: Option<MeshField>,
    /// Maillage grossier pour le ray tracing.
    pub vertices: Vec<Vertex3d>,
    pub indices: Vec<u32>,
    /// Couleur moyenne (linéaire).
    pub color: [f32; 3],
}

impl MailleMesh {
    /// Niveau le plus fin d'au plus `max` triangles (sinon le plus grossier), sans compter
    /// le volume d'un modèle fait par [`MailleMesh::from_lod_mesh_with_volume`].
    fn level_under(&self, max: usize) -> usize {
        let has_volume =
            self.levels.len() > 1 && self.levels.last().is_some_and(|l| l.triangles == 8);
        let count = self.levels.len() - usize::from(has_volume);
        (0..count)
            .find(|&l| self.levels[l].triangles <= max)
            .unwrap_or(count.saturating_sub(1))
    }

    /// Indices d'un niveau (niveaux rangés du plus grossier au plus fin).
    fn level_indices(&self, level: usize) -> &[u32] {
        let start = self.levels.get(level + 1).map_or(0, |l| l.index_end);
        &self.indices[start..self.levels[level].index_end]
    }

    /// Prépare le double du modèle ; `foliage` : feuillage ajouré (deux faces).
    pub(crate) fn proxy(&self, foliage: bool) -> MailleProxy {
        let fine = self.level_indices(self.level_under(FIELD_TRIANGLES));
        let field = MeshField::from_triangles(
            fine.as_chunks::<3>().0.iter().map(|tri| {
                tri.map(|i| {
                    let v = &self.vertices[i as usize];
                    (Vec3::from(v.position), linear(v.color))
                })
            }),
            if foliage { FOLIAGE_MIN_AREA } else { 0.0 },
        );
        // Maillage grossier : seulement les sommets utilisés, renumérotés.
        let mut remap: HashMap<u32, u32> = HashMap::new();
        let mut vertices = Vec::new();
        let mut sum = [0.0f32; 3];
        let indices = self
            .level_indices(self.level_under(PROXY_TRIANGLES))
            .iter()
            .map(|&i| {
                *remap.entry(i).or_insert_with(|| {
                    let v = &self.vertices[i as usize];
                    let c = linear(v.color);
                    for k in 0..3 {
                        sum[k] += c[k];
                    }
                    vertices.push(Vertex3d {
                        position: v.position,
                        normal: v.normal,
                        uv: [0.0; 2],
                    });
                    (vertices.len() - 1) as u32
                })
            })
            .collect();
        let n = vertices.len().max(1) as f32;
        MailleProxy {
            field,
            vertices,
            indices,
            color: sum.map(|x| x / n),
        }
    }
}

fn linear(c: [u8; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]].map(|x| f32::from(x) / 255.0)
}

/// Une occurrence proche de la caméra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NearInstance {
    /// Identifiant du modèle Maille.
    pub model: u32,
    pub transform: Mat4,
}

/// Grille des occurrences d'un modèle (cases de [`GRID_CELL`] m, X et Z).
#[derive(Default)]
pub(crate) struct NearGrid {
    cells: HashMap<(i32, i32), Vec<u32>>,
    max_radius: f32,
    /// Déjà parcouru une fois en entier : la grille n'est construite qu'à la deuxième
    /// recherche (occurrences renvoyées à chaque image : elle ne servirait qu'une fois).
    scanned: bool,
}

fn cell_of(x: f32, z: f32) -> (i32, i32) {
    (
        (x / GRID_CELL).floor() as i32,
        (z / GRID_CELL).floor() as i32,
    )
}

/// Liste des occurrences proches, gardée tant que la caméra reste dans la même case.
#[derive(Default)]
pub(crate) struct NearCache {
    key: Option<(IVec3, u32, u64)>,
    list: Vec<NearInstance>,
}

impl NearCache {
    pub fn list(&self) -> &[NearInstance] {
        &self.list
    }

    /// Occurrences à moins de `radius` m de l'œil (surface de leur sphère), plus une marge
    /// d'une case. `version` change quand un modèle ou des occurrences changent.
    pub fn update<'a>(
        &mut self,
        eye: Vec3,
        radius: f32,
        version: u64,
        models: impl Iterator<Item = (u32, (Vec3, f32), &'a [MailleInstance], &'a mut NearGrid)>,
    ) {
        if !eye.is_finite() {
            return;
        }
        let cell = (eye / NEAR_CELL).floor();
        let key = (cell.as_ivec3(), radius.to_bits(), version);
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.list.clear();
        let center = (cell + Vec3::splat(0.5)) * NEAR_CELL;
        let radius = radius + NEAR_CELL;
        let mut found: Vec<(f32, NearInstance)> = Vec::new();
        for (model, sphere, instances, grid) in models {
            let mut test = |i: &MailleInstance| {
                let t = &i.transform;
                let c = t.transform_point3(sphere.0);
                let gap = c.distance(center) - sphere.1 * t.x_axis.truncate().length();
                if gap <= radius && t.is_finite() {
                    found.push((
                        gap,
                        NearInstance {
                            model,
                            transform: *t,
                        },
                    ));
                }
            };
            if instances.len() < GRID_MIN || !grid.scanned {
                grid.scanned = true;
                instances.iter().for_each(&mut test);
                continue;
            }
            if grid.cells.is_empty() {
                for (k, i) in instances.iter().enumerate() {
                    let c = i.transform.transform_point3(sphere.0);
                    grid.cells
                        .entry(cell_of(c.x, c.z))
                        .or_default()
                        .push(k as u32);
                    let r = sphere.1 * i.transform.x_axis.truncate().length();
                    if r.is_finite() {
                        grid.max_radius = grid.max_radius.max(r);
                    }
                }
            }
            let far = radius + grid.max_radius;
            let lo = cell_of(center.x - far, center.z - far);
            let hi = cell_of(center.x + far, center.z + far);
            let area =
                (i64::from(hi.0) - i64::from(lo.0) + 1) * (i64::from(hi.1) - i64::from(lo.1) + 1);
            if area > instances.len() as i64 {
                instances.iter().for_each(&mut test);
                continue;
            }
            for z in lo.1..=hi.1 {
                for x in lo.0..=hi.0 {
                    for &k in grid.cells.get(&(x, z)).into_iter().flatten() {
                        test(&instances[k as usize]);
                    }
                }
            }
        }
        if found.len() > NEAR_MAX {
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            found.truncate(NEAR_MAX);
        }
        self.list.extend(found.into_iter().map(|(_, i)| i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::maille::{TreeSettings, tree_mesh};

    #[test]
    fn tree_proxy_is_small_and_porous() {
        let tree = tree_mesh(&TreeSettings::default());
        let mesh = MailleMesh::from_lod_mesh_with_volume(&tree, "arbre").unwrap();
        let p = mesh.proxy(true);
        let triangles = p.indices.len() / 3;
        assert!(triangles > 8 && triangles <= PROXY_TRIANGLES, "{triangles}");
        assert!(p.color[1] > p.color[2], "{:?}", p.color);
        let leaves = p.field.unwrap();
        let solid = mesh.proxy(false).field.unwrap();
        assert!(leaves.surface_voxels > 100, "{}", leaves.surface_voxels);
        assert!(leaves.surface_voxels < solid.surface_voxels);
        // Le pied du tronc est plein, le vide à côté du tronc est vide.
        assert!(leaves.distance(Vec3::new(0.0, 0.5, 0.0)) < 0.5);
        assert!(leaves.distance(Vec3::new(2.0, 0.5, 0.0)) > 0.8);
    }

    #[test]
    fn near_list_matches_a_full_scan_and_is_kept() {
        let instances: Vec<MailleInstance> = (0..100 * 100)
            .map(|i| {
                let p = Vec3::new((i % 100) as f32 * 10.0, 0.0, (i / 100) as f32 * 10.0);
                MailleInstance::new(p, 0.0, 1.0)
            })
            .collect();
        let sphere = (Vec3::Y, 2.0);
        let mut grid = NearGrid::default();
        let mut cache = NearCache::default();
        let mut run = |eye: Vec3, version: u64| {
            let it = std::iter::once((7, sphere, &instances[..], &mut grid));
            cache.update(eye, 50.0, version, it);
            let mut list: Vec<(i32, i32)> = cache
                .list()
                .iter()
                .map(|i| {
                    let p = i.transform.w_axis;
                    (p.x as i32, p.z as i32)
                })
                .collect();
            list.sort_unstable();
            list
        };
        let eye = Vec3::new(500.0, 1.7, 500.0);
        // Première recherche : parcours complet ; la suivante passe par la grille.
        let scan = run(eye, 1);
        let grid = run(eye, 2);
        assert_eq!(scan, grid);
        assert!(scan.len() > 70 && scan.len() < 200, "{}", scan.len());
        // Même case, même version : liste gardée ; plus loin : autres arbres.
        assert_eq!(run(eye + Vec3::X, 2), grid);
        assert_ne!(run(eye + Vec3::X * 100.0, 2), grid);
    }
}
