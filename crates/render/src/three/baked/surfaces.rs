//! Du décor aux tuiles : quelles briques, quelles faces et quelles couches un décor occupe, et où
//! se trouve la surface que représente chaque texel.

use std::collections::BTreeMap;

use glam::{DVec3, IVec3, Mat4, Vec2, Vec3};

use super::{FACE_MIN, SIDE, tangents};
use crate::three::model::ModelData;

/// Une surface à moins de cette distance de la limite d'une couche est rangée dans les deux.
const SHARED: f32 = 0.02;
/// Recul depuis le bord d'un triangle (m).
const INSET: f32 = 0.005;
/// Triangles examinés au plus pour placer un texel : les plus grands.
const MOST_TRIANGLES: usize = 384;

/// Surfaces du décor immobile, dans le monde.
#[derive(Debug, Clone, Default)]
pub struct Solids {
    /// Point d'où sont mesurées les positions.
    pub(super) origin: DVec3,
    pub(super) triangles: Vec<Triangle>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Triangle {
    pub(super) at: [Vec3; 3],
    pub(super) normals: [Vec3; 3],
}

impl Solids {
    /// Décor vide, aux positions mesurées depuis `origin`.
    #[must_use]
    pub fn new(origin: DVec3) -> Self {
        Self {
            origin,
            triangles: Vec::new(),
        }
    }

    /// Ajoute un objet immobile.
    pub fn add(&mut self, model: &ModelData, transform: Mat4) {
        let turn = glam::Mat3::from_mat4(transform).inverse().transpose();
        if !turn.is_finite() {
            return;
        }
        for mesh in &model.meshes {
            let vertex = |i: u32| mesh.vertices.get(i as usize);
            for corner in mesh.indices.as_chunks::<3>().0 {
                let (Some(a), Some(b), Some(c)) =
                    (vertex(corner[0]), vertex(corner[1]), vertex(corner[2]))
                else {
                    continue;
                };
                let at = [a, b, c].map(|v| transform.transform_point3(v.position.into()));
                let flat = (at[1] - at[0]).cross(at[2] - at[0]).normalize_or_zero();
                if flat == Vec3::ZERO || !at.iter().all(|p| p.is_finite()) {
                    continue;
                }
                let normals = [a, b, c].map(|v| (turn * Vec3::from(v.normal)).normalize_or(flat));
                self.triangles.push(Triangle { at, normals });
            }
        }
    }

    /// Nombre de triangles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.triangles.len()
    }

    /// Vrai sans aucune surface.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// Coins bas et haut du décor.
    pub(super) fn bounds(&self) -> (Vec3, Vec3) {
        (self.triangles.iter().flat_map(|t| t.at))
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p), hi.max(p))
            })
    }

    /// Surface totale (m²).
    pub(super) fn area(&self) -> f32 {
        let sum: f64 = (self.triangles.iter())
            .map(|t| f64::from((t.at[1] - t.at[0]).cross(t.at[2] - t.at[0]).length()) * 0.5)
            .sum();
        sum as f32
    }
}

/// Place d'une tuile : axe, côté, couche (en voxels) et brique dans le plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TileKey {
    pub(super) axis: u8,
    pub(super) back: bool,
    pub(super) layer: i32,
    pub(super) u: i32,
    pub(super) v: i32,
}

impl TileKey {
    /// Brique de la grille.
    pub(super) fn brick(&self) -> IVec3 {
        let axis = usize::from(self.axis);
        let (u, v) = tangents(axis);
        let mut b = IVec3::ZERO;
        b[axis] = self.layer.div_euclid(SIDE);
        b[u] = self.u;
        b[v] = self.v;
        b
    }

    /// Rang dans la brique.
    pub(super) fn entry(&self) -> u32 {
        (u32::from(self.axis) * 2 + u32::from(self.back)) * 4 + self.layer.rem_euclid(SIDE) as u32
    }

    fn sign(&self) -> f32 {
        if self.back { -1.0 } else { 1.0 }
    }
}

/// Triangles de chaque tuile. `voxel` : côté d'un voxel, `corner` : coin bas de la grille.
pub(super) fn tiles_of(solids: &Solids, corner: Vec3, voxel: f32) -> BTreeMap<TileKey, Vec<u32>> {
    let side = voxel * SIDE as f32;
    let mut out: BTreeMap<TileKey, Vec<u32>> = BTreeMap::new();
    let mut polygon = Vec::with_capacity(8);
    let mut spare = Vec::with_capacity(8);
    for (index, t) in solids.triangles.iter().enumerate() {
        let at = t.at.map(|p| p - corner);
        for axis in 0..3 {
            let (u, v) = tangents(axis);
            for back in [false, true] {
                let sign = if back { -1.0 } else { 1.0 };
                if !(t.normals.iter())
                    .any(|n| n[axis] * sign > 0.0 && n[axis] * n[axis] >= FACE_MIN)
                {
                    continue;
                }
                let low = at[0].min(at[1]).min(at[2]) / side;
                let high = at[0].max(at[1]).max(at[2]) / side;
                let cells = |k: usize| {
                    let a = low[k].floor() as i32;
                    a..=((high[k].ceil() as i32) - 1).max(a)
                };
                for cu in cells(u) {
                    for cv in cells(v) {
                        polygon.clear();
                        polygon.extend_from_slice(&at);
                        for (k, limit, above) in [
                            (u, cu as f32 * side, true),
                            (u, (cu + 1) as f32 * side, false),
                            (v, cv as f32 * side, true),
                            (v, (cv + 1) as f32 * side, false),
                        ] {
                            clip(&mut polygon, &mut spare, k, limit, above);
                        }
                        // Une brique seulement touchée par un bord n'a rien à garder.
                        let fan = polygon
                            .windows(2)
                            .map(|e| (e[0] - polygon[0]).cross(e[1] - polygon[0]).length());
                        if fan.sum::<f32>() < 1e-6 {
                            continue;
                        }
                        let (lo, hi) = polygon.iter().fold((f32::MAX, f32::MIN), |(a, b), p| {
                            (a.min(p[axis]), b.max(p[axis]))
                        });
                        let layer = |d: f32| (d / voxel + 0.5).floor() as i32;
                        for layer in layer(lo - SHARED)..=layer(hi + SHARED) {
                            let key = TileKey {
                                axis: axis as u8,
                                back,
                                layer,
                                u: cu,
                                v: cv,
                            };
                            out.entry(key).or_default().push(index as u32);
                        }
                    }
                }
            }
        }
    }
    for list in out.values_mut() {
        if list.len() > MOST_TRIANGLES {
            let size = |i: u32| {
                let t = &solids.triangles[i as usize].at;
                (t[1] - t[0]).cross(t[2] - t[0]).length_squared()
            };
            list.sort_by(|a, b| size(*b).total_cmp(&size(*a)));
            list.truncate(MOST_TRIANGLES);
        }
    }
    out
}

/// Garde la partie de `polygon` d'un côté d'un plan.
fn clip(polygon: &mut Vec<Vec3>, spare: &mut Vec<Vec3>, axis: usize, limit: f32, above: bool) {
    spare.clear();
    let side = |p: Vec3| {
        if above {
            p[axis] - limit
        } else {
            limit - p[axis]
        }
    };
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        let (da, db) = (side(a), side(b));
        if da >= 0.0 {
            spare.push(a);
        }
        if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
            spare.push(a + (b - a) * (da / (da - db)));
        }
    }
    std::mem::swap(polygon, spare);
}

/// Surface que représente un texel : place et normale, et sa place dans la tuile (0 à 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spot {
    pub(super) at: Vec3,
    pub(super) normal: Vec3,
    pub(super) uv: Vec2,
}

/// Point du décor le plus proche du texel `uv` de la tuile, vu de face.
pub(super) fn spot(
    solids: &Solids,
    list: &[u32],
    key: TileKey,
    (corner, voxel): (Vec3, f32),
    uv: Vec2,
) -> Option<Spot> {
    let axis = usize::from(key.axis);
    let (u, v) = tangents(axis);
    let side = voxel * SIDE as f32;
    let base = Vec2::new(key.u as f32, key.v as f32);
    let wanted = (base + uv) * side;
    let middle = key.layer as f32 * voxel;
    let mut best: Option<(f32, f32, Spot)> = None;
    for &i in list {
        let t = &solids.triangles[i as usize];
        let at = t.at.map(|p| p - corner);
        let flat = at.map(|p| Vec2::new(p[u], p[v]));
        let w = nearest(wanted, flat);
        // Le bord d'un mur touche souvent la face d'un autre : on mesure un peu en dedans.
        let middle_of = (at[0] + at[1] + at[2]) / 3.0;
        let edge = at[0] * w.x + at[1] * w.y + at[2] * w.z;
        let inward = if w.min_element() < 1e-3 {
            (INSET / edge.distance(middle_of).max(1e-6)).min(0.5)
        } else {
            0.0
        };
        let w = w.lerp(Vec3::splat(1.0 / 3.0), inward);
        let p = edge.lerp(middle_of, inward);
        let normal =
            (t.normals[0] * w.x + t.normals[1] * w.y + t.normals[2] * w.z).normalize_or_zero();
        if normal[axis] * key.sign() < 0.1 {
            continue;
        }
        let found = Vec2::new(p[u], p[v]);
        // Comparé avant la retouche vers le dedans : sinon, sur la diagonale d'une vitre posée devant
        // un mur, le mur caché derrière l'emporterait, et sa nuit ferait une tache sur la vitre.
        let near = Vec2::new(edge[u], edge[v]);
        let deep = ((edge[axis] - middle).abs() - voxel * 0.5 - SHARED).max(0.0);
        let cost = near.distance_squared(wanted) + deep * deep;
        let out = edge[axis] * key.sign();
        let better = best.is_none_or(|(c, o, _)| cost < c - 1e-8 || (cost < c + 1e-8 && out > o));
        if better {
            let spot = Spot {
                at: p + corner,
                normal,
                uv: (found / side - base).clamp(Vec2::ZERO, Vec2::ONE),
            };
            best = Some((cost, out, spot));
        }
    }
    best.map(|(_, _, spot)| spot)
}

/// Poids des sommets au point du triangle le plus proche de `p`.
fn nearest(p: Vec2, [a, b, c]: [Vec2; 3]) -> Vec3 {
    let area = (b - a).perp_dot(c - a);
    if area.abs() > 1e-9 {
        let w = Vec3::new(
            (c - b).perp_dot(p - b),
            (a - c).perp_dot(p - c),
            (b - a).perp_dot(p - a),
        ) / area;
        if w.min_element() >= 0.0 {
            return w;
        }
    }
    let along = |from: Vec2, to: Vec2| {
        let d = to - from;
        let t = ((p - from).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0);
        (t, (from + d * t).distance_squared(p))
    };
    let (ab, dab) = along(a, b);
    let (bc, dbc) = along(b, c);
    let (ca, dca) = along(c, a);
    if dab <= dbc && dab <= dca {
        Vec3::new(1.0 - ab, ab, 0.0)
    } else if dbc <= dca {
        Vec3::new(0.0, 1.0 - bc, bc)
    } else {
        Vec3::new(ca, 0.0, 1.0 - ca)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_nearest_point_of_a_triangle() {
        let t = [Vec2::ZERO, Vec2::X, Vec2::Y];
        let at = |p: Vec2| {
            let w = nearest(p, t);
            assert!((w.element_sum() - 1.0).abs() < 1e-5);
            t[0] * w.x + t[1] * w.y + t[2] * w.z
        };
        assert!(at(Vec2::splat(0.2)).distance(Vec2::splat(0.2)) < 1e-6);
        assert!(at(Vec2::splat(2.0)).distance(Vec2::splat(0.5)) < 1e-6);
        assert!(at(Vec2::new(-1.0, 0.3)).distance(Vec2::new(0.0, 0.3)) < 1e-6);
        assert!(at(Vec2::new(5.0, -1.0)).distance(Vec2::X) < 1e-6);
    }

    #[test]
    fn a_floor_fills_one_layer_of_one_face() {
        let mut solids = Solids::new(DVec3::ZERO);
        let at = [
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];
        solids.triangles.push(Triangle {
            at,
            normals: [Vec3::Y; 3],
        });
        let tiles = tiles_of(&solids, Vec3::ZERO, 0.25);
        assert_eq!(tiles.len(), 6, "{:?}", tiles.keys());
        assert!(tiles.keys().all(|k| k.axis == 1 && !k.back && k.layer == 0));
        // Brique entamée : le texel du coin vide prend le bord de la surface.
        let key = TileKey {
            axis: 1,
            back: false,
            layer: 0,
            u: 1,
            v: 1,
        };
        let s = spot(&solids, &tiles[&key], key, (Vec3::ZERO, 0.25), Vec2::ONE).unwrap();
        assert!((s.at - Vec3::new(1.5, 0.0, 1.5)).length() < 0.01, "{s:?}");
    }

    #[test]
    fn a_pane_hides_the_wall_behind_it_up_to_its_diagonal_and_edges() {
        let mut solids = Solids::new(DVec3::ZERO);
        // Un sol, et une plaque posée un centimètre au-dessus.
        for (size, y) in [(4.0, 0.0), (1.0, 0.01)] {
            let p = |x: f32, z: f32| Vec3::new(x * size, y, z * size);
            for at in [
                [p(0.0, 0.0), p(1.0, 1.0), p(1.0, 0.0)],
                [p(0.0, 0.0), p(0.0, 1.0), p(1.0, 1.0)],
            ] {
                solids.triangles.push(Triangle {
                    at,
                    normals: [Vec3::Y; 3],
                });
            }
        }
        let tiles = tiles_of(&solids, Vec3::ZERO, 0.25);
        let key = TileKey {
            axis: 1,
            back: false,
            layer: 0,
            u: 0,
            v: 0,
        };
        for j in 0..=8 {
            for i in 0..=8 {
                let uv = Vec2::new(i as f32, j as f32) / 8.0;
                let s = spot(&solids, &tiles[&key], key, (Vec3::ZERO, 0.25), uv).unwrap();
                assert!(s.at.y > 0.009, "texel {i}, {j} mesuré dessous : {s:?}");
            }
        }
    }
}
