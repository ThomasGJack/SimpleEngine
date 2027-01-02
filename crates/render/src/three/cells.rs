//! Grand maillage rangé par cases, pour n'en dessiner que ce qui touche une vue.
//!
//! Un terrain d'un kilomètre est souvent un seul maillage : refaire l'ombre d'une voiture, c'était
//! redessiner tout le sol sur quelques mètres de carte. Ses triangles sont ici rangés par cases du
//! plus grand plan de sa boîte ; une vue ne dessine que les cases qu'elle touche, pour la même image.

use std::ops::Range;

use glam::{Mat4, Vec3};

use super::cull::Frustum;
use super::model::MeshData;

/// Un maillage plus simple se dessine d'un coup.
const MIN_TRIANGLES: usize = 8192;
/// Un maillage plus petit (m) tient en général tout entier dans une vue.
const MIN_SIZE: f32 = 30.0;
/// Triangles visés par case.
const PER_CELL: usize = 384;
/// Cases par côté au plus.
const MOST: usize = 24;

/// Case : ses triangles à la suite dans les indices rangés, et sa boîte.
#[derive(Debug, Clone, PartialEq)]
struct Cell {
    indices: Range<u32>,
    lo: Vec3,
    hi: Vec3,
}

/// Cases d'un maillage.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cells(Vec<Cell>);

impl Cells {
    /// Cases de `mesh` et ses indices rangés ; `None` : il n'y gagnerait rien.
    pub(crate) fn of(mesh: &MeshData) -> Option<(Self, Vec<u32>)> {
        let triangles = mesh.indices.as_chunks::<3>().0;
        if triangles.len() < MIN_TRIANGLES
            || !mesh.skin.is_empty()
            || !mesh.morph_targets.is_empty()
        {
            return None;
        }
        let place = |i: u32| {
            mesh.vertices
                .get(i as usize)
                .map(|v| Vec3::from(v.position))
        };
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for i in &mesh.indices {
            let p = place(*i)?;
            (lo, hi) = (lo.min(p), hi.max(p));
        }
        let size = hi - lo;
        if !size.is_finite() || size.max_element() < MIN_SIZE {
            return None;
        }
        let thin = size.min_position();
        let [u, v] = [(thin + 1) % 3, (thin + 2) % 3];
        let side = ((triangles.len() / PER_CELL) as f32).sqrt().ceil() as usize;
        let side = side.clamp(2, MOST);
        let case = |t: &[u32; 3]| {
            let middle = (place(t[0])? + place(t[1])? + place(t[2])?) / 3.0;
            let at = |k: usize| {
                let share = (middle[k] - lo[k]) / size[k].max(1e-6);
                ((share * side as f32) as usize).min(side - 1)
            };
            Some(at(v) * side + at(u))
        };
        let mut lists: Vec<Vec<u32>> = vec![Vec::new(); side * side];
        for t in triangles {
            lists.get_mut(case(t)?)?.extend(t);
        }
        let mut indices = Vec::with_capacity(mesh.indices.len());
        let cells = (lists.into_iter().filter(|l| !l.is_empty()))
            .map(|list| {
                let first = indices.len() as u32;
                let corners = || list.iter().filter_map(|i| place(*i));
                indices.extend(&list);
                Cell {
                    indices: first..indices.len() as u32,
                    lo: corners().fold(Vec3::INFINITY, Vec3::min),
                    hi: corners().fold(Vec3::NEG_INFINITY, Vec3::max),
                }
            })
            .collect();
        Some((Self(cells), indices))
    }

    /// Suites d'indices à dessiner dans la vue `view` d'une instance posée par `transform`.
    pub(crate) fn seen(&self, view: &Frustum, transform: Mat4) -> Vec<Range<u32>> {
        let mut out: Vec<Range<u32>> = Vec::new();
        for cell in &self.0 {
            let corners: [Vec3; 8] = std::array::from_fn(|k| {
                let end = |bit: usize, axis: usize| {
                    if k >> bit & 1 == 1 {
                        cell.hi[axis]
                    } else {
                        cell.lo[axis]
                    }
                };
                transform.transform_point3(Vec3::new(end(0, 0), end(1, 1), end(2, 2)))
            });
            if !view.may_see(&corners) {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.end == cell.indices.start => last.end = cell.indices.end,
                _ => out.push(cell.indices.clone()),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::model::Vertex3d;

    /// Sol de 100 m de côté, 100 × 100 carreaux.
    fn ground() -> MeshData {
        let mut mesh = MeshData::empty("sol", 0);
        for z in 0..=100 {
            for x in 0..=100 {
                mesh.vertices.push(Vertex3d {
                    position: [x as f32 - 50.0, 0.0, z as f32 - 50.0],
                    normal: [0.0, 1.0, 0.0],
                    uv: [0.0; 2],
                });
            }
        }
        for z in 0..100 {
            for x in 0..100 {
                let i = z * 101 + x;
                mesh.indices
                    .extend([i, i + 101, i + 1, i + 1, i + 101, i + 102]);
            }
        }
        mesh
    }

    #[test]
    fn a_small_view_draws_only_what_it_touches() {
        let mesh = ground();
        let (cells, indices) = Cells::of(&mesh).unwrap();
        // Les mêmes triangles, dans un autre ordre.
        let sorted = |indices: &[u32]| {
            let mut t = indices.as_chunks::<3>().0.to_vec();
            t.sort_unstable();
            t
        };
        assert_eq!(sorted(&indices), sorted(&mesh.indices));
        // Vue de 4 m de côté, du dessus, autour de (10, 20), sur un sol déplacé de 5 m.
        let down = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let proj =
            glam::camera::rh::proj::directx::orthographic(8.0, 12.0, -22.0, -18.0, -50.0, 50.0);
        let moved = Mat4::from_translation(Vec3::X * 5.0);
        let seen = cells.seen(&Frustum::from_view_proj(proj * down), moved);
        let drawn: u32 = seen.iter().map(|r| r.end - r.start).sum();
        assert!(
            drawn > 0 && drawn < mesh.indices.len() as u32 / 20,
            "{drawn}"
        );
        // Aucun triangle visible ne manque.
        let kept: std::collections::HashSet<[u32; 3]> = (seen.into_iter())
            .flat_map(|r| {
                indices[r.start as usize..r.end as usize]
                    .as_chunks::<3>()
                    .0
                    .to_vec()
            })
            .collect();
        let clip = proj * down * moved;
        for t in mesh.indices.as_chunks::<3>().0 {
            let inside = t.iter().any(|i| {
                let p = clip.project_point3(Vec3::from(mesh.vertices[*i as usize].position));
                p.x.abs() <= 1.0 && p.y.abs() <= 1.0
            });
            assert!(!inside || kept.contains(t));
        }
    }

    #[test]
    fn a_small_object_stays_whole() {
        let mut mesh = ground();
        for v in &mut mesh.vertices {
            v.position = v.position.map(|p| p * 0.02);
        }
        assert!(Cells::of(&mesh).is_none());
    }
}
