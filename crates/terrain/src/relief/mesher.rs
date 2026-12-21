//! Maillage d'un morceau de relief par **Surface Nets** : un sommet par cellule traversée
//! par la surface, un quadrilatère par arête du réseau où la densité change de signe.
//!
//! Étanchéité entre morceaux : chaque arête du réseau global appartient à un seul morceau
//! (celui qui contient son point de départ), les densités sont calculées depuis l'indice
//! global du point (mêmes flottants des deux côtés) et chaque morceau échantillonne une
//! cellule de plus autour de lui. Deux morceaux voisins produisent donc exactement les mêmes
//! sommets sur leur frontière, sans fissure ni jupe.

use glam::Vec3;

use super::{ChunkKey, Relief};
use crate::TerrainMesh;

/// Maillage d'un morceau, en coordonnées monde (vide s'il n'y a pas de surface).
#[must_use]
pub fn relief_chunk_mesh(relief: &Relief, key: ChunkKey) -> TerrainMesh {
    let mut mesh = TerrainMesh::default();
    if !relief.chunk_may_have_surface(key) {
        return mesh;
    }
    let n = i64::from(relief.chunk_voxels);
    let base = [
        i64::from(key.x) * n,
        i64::from(key.y) * n,
        i64::from(key.z) * n,
    ];
    let (lo, hi) = relief.chunk_bounds(key);
    let margin = Vec3::splat(relief.voxel * 2.0);
    let ops = relief.ops_touching(lo - margin, hi + margin);

    // Points d'indice local -1 ..= n + 1 (s = n + 3 par axe).
    let s = (n + 3) as usize;
    let idx = |i: usize, j: usize, k: usize| (k * s + j) * s + i;
    let point = |i: usize, j: usize, k: usize| {
        relief.lattice_point(
            base[0] + i as i64 - 1,
            base[1] + j as i64 - 1,
            base[2] + k as i64 - 1,
        )
    };
    let mut dens = vec![0.0f32; s * s * s];
    let mut any_solid = false;
    let mut any_air = false;
    for k in 0..s {
        for j in 0..s {
            for i in 0..s {
                let d = relief.density_with(point(i, j, k), &ops);
                any_solid |= d < 0.0;
                any_air |= d >= 0.0;
                dens[idx(i, j, k)] = d;
            }
        }
    }
    if !(any_solid && any_air) {
        return mesh;
    }

    // Cellules d'indice local -1 ..= n (c = n + 2 par axe) : sommet de Surface Nets.
    let c = (n + 2) as usize;
    let cidx = |i: usize, j: usize, k: usize| (k * c + j) * c + i;
    let mut cell_vertex = vec![u32::MAX; c * c * c];
    const CORNERS: [[usize; 3]; 8] = [
        [0, 0, 0],
        [1, 0, 0],
        [0, 1, 0],
        [1, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [0, 1, 1],
        [1, 1, 1],
    ];
    const EDGES: [[usize; 2]; 12] = [
        [0, 1],
        [2, 3],
        [4, 5],
        [6, 7],
        [0, 2],
        [1, 3],
        [4, 6],
        [5, 7],
        [0, 4],
        [1, 5],
        [2, 6],
        [3, 7],
    ];
    for k in 0..c {
        for j in 0..c {
            for i in 0..c {
                let d: [f32; 8] = CORNERS.map(|o| dens[idx(i + o[0], j + o[1], k + o[2])]);
                let solid = d.iter().filter(|v| **v < 0.0).count();
                if solid == 0 || solid == 8 {
                    continue;
                }
                let p: [Vec3; 8] = CORNERS.map(|o| point(i + o[0], j + o[1], k + o[2]));
                let mut sum = Vec3::ZERO;
                let mut count = 0.0;
                for [a, b] in EDGES {
                    if (d[a] < 0.0) != (d[b] < 0.0) {
                        let t = (d[a] / (d[a] - d[b])).clamp(0.0, 1.0);
                        sum += p[a].lerp(p[b], t);
                        count += 1.0;
                    }
                }
                let v = sum / count;
                let nrm = gradient(relief, &ops, v);
                let index = mesh.positions.len() as u32;
                mesh.positions.push(v.to_array());
                mesh.normals.push(nrm.to_array());
                mesh.uvs.push([v.x * 0.125, v.z * 0.125 + v.y * 0.125]);
                cell_vertex[cidx(i, j, k)] = index;
            }
        }
    }

    // Arêtes possédées : point de départ d'indice local 0 .. n - 1 sur chaque axe, soit
    // l'indice de tableau 1 ..= n.
    let n = n as usize;
    for k in 1..=n {
        for j in 1..=n {
            for i in 1..=n {
                let d0 = dens[idx(i, j, k)];
                for axis in 0..3 {
                    let (oi, oj, ok) = match axis {
                        0 => (i + 1, j, k),
                        1 => (i, j + 1, k),
                        _ => (i, j, k + 1),
                    };
                    let d1 = dens[idx(oi, oj, ok)];
                    if (d0 < 0.0) == (d1 < 0.0) {
                        continue;
                    }
                    // Cellule d'indice local g a l'indice de tableau g + 1 ; le point de
                    // tableau (i, j, k) est la cellule de tableau (i, j, k) en son coin bas.
                    // Les 4 cellules autour de l'arête : décalées de -1 sur les deux autres axes.
                    let cell =
                        |di: usize, dj: usize, dk: usize| cell_vertex[cidx(i - di, j - dj, k - dk)];
                    let quad = match axis {
                        // Axes (b, c) = (y, z), puis (z, x), puis (x, y) : b × c = axe.
                        0 => [cell(0, 1, 1), cell(0, 0, 1), cell(0, 0, 0), cell(0, 1, 0)],
                        1 => [cell(1, 0, 1), cell(1, 0, 0), cell(0, 0, 0), cell(0, 0, 1)],
                        _ => [cell(1, 1, 0), cell(0, 1, 0), cell(0, 0, 0), cell(1, 0, 0)],
                    };
                    if quad.contains(&u32::MAX) {
                        continue;
                    }
                    // Roche au départ, air à l'arrivée : la face regarde vers +axe.
                    let [a, b, cc, dd] = quad;
                    if d0 < 0.0 {
                        mesh.indices.extend_from_slice(&[a, b, cc, a, cc, dd]);
                    } else {
                        mesh.indices.extend_from_slice(&[a, cc, b, a, dd, cc]);
                    }
                }
            }
        }
    }
    mesh
}

fn gradient(relief: &Relief, ops: &[&super::SculptOp], p: Vec3) -> Vec3 {
    let e = relief.voxel * 0.5;
    let d = |q: Vec3| relief.density_with(q, ops);
    Vec3::new(
        d(p + Vec3::X * e) - d(p - Vec3::X * e),
        d(p + Vec3::Y * e) - d(p - Vec3::Y * e),
        d(p + Vec3::Z * e) - d(p - Vec3::Z * e),
    )
    .try_normalize()
    .unwrap_or(Vec3::Y)
}

/// Maillage d'une colonne de morceaux `(x, z)` : tous les étages réunis (coordonnées monde).
#[must_use]
pub fn relief_column_mesh(relief: &Relief, x: u32, z: u32) -> TerrainMesh {
    let mut out = TerrainMesh::default();
    for y in 0..relief.chunk_grid()[1] {
        let m = relief_chunk_mesh(relief, ChunkKey { x, y, z });
        let offset = out.positions.len() as u32;
        out.positions.extend_from_slice(&m.positions);
        out.normals.extend_from_slice(&m.normals);
        out.uvs.extend_from_slice(&m.uvs);
        out.indices.extend(m.indices.iter().map(|i| i + offset));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{SculptMode, SculptOp, Shape};
    use super::*;
    use std::collections::HashMap;

    /// Nombre de triangles par arête (sommets soudés par position exacte).
    pub(crate) fn edge_counts(meshes: &[TerrainMesh]) -> HashMap<([u32; 3], [u32; 3]), u32> {
        let mut edges = HashMap::new();
        for m in meshes {
            let key = |i: u32| m.positions[i as usize].map(f32::to_bits);
            for t in m.indices.chunks(3) {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let (ka, kb) = (key(a), key(b));
                    let e = if ka < kb { (ka, kb) } else { (kb, ka) };
                    *edges.entry(e).or_insert(0) += 1;
                }
            }
        }
        edges
    }

    #[test]
    fn floating_rock_is_closed_across_chunks() {
        let mut r = Relief::flat(
            "boule",
            Vec3::splat(-16.0),
            Vec3::splat(16.0),
            1.0,
            8,
            -100.0,
        )
        .expect("relief");
        // Boule à cheval sur 8 morceaux, et sol de base hors région.
        r.sculpt(SculptOp {
            mode: SculptMode::Add,
            shape: Shape::Sphere {
                center: [0.3, 0.2, -0.4],
                radius: 6.5,
            },
            smooth: 0.0,
        })
        .expect("boule");
        let g = r.chunk_grid();
        let mut meshes = Vec::new();
        for z in 0..g[2] {
            for y in 0..g[1] {
                for x in 0..g[0] {
                    meshes.push(relief_chunk_mesh(&r, ChunkKey { x, y, z }));
                }
            }
        }
        let tris: usize = meshes.iter().map(TerrainMesh::triangle_count).sum();
        assert!(tris > 500, "{tris} triangles");
        let edges = edge_counts(&meshes);
        assert!(
            edges.values().all(|c| c % 2 == 0),
            "arête ouverte : la boule doit être fermée, coutures comprises"
        );
        // Normales vers l'extérieur.
        let m = meshes
            .iter()
            .find(|m| !m.indices.is_empty())
            .expect("maillage");
        let t = &m.indices[0..3];
        let p: Vec<Vec3> = t
            .iter()
            .map(|i| Vec3::from(m.positions[*i as usize]))
            .collect();
        let face = (p[1] - p[0]).cross(p[2] - p[0]);
        let center = (p[0] + p[1] + p[2]) / 3.0 - Vec3::new(0.3, 0.2, -0.4);
        assert!(face.dot(center) > 0.0, "triangle tourné vers l'extérieur");
    }
}
