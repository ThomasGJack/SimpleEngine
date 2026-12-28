//! Grottes. Un heightmap ne peut pas faire de surplomb : une grotte est donc un tunnel
//! (spline 3D + rayon) avec son propre maillage en tube, et un trou est percé dans le
//! maillage du terrain là où le tunnel traverse la surface (entrée).

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::mesh::TerrainMesh;
use crate::spline::check_length;
use crate::{Heightmap, TerrainError};

/// Tunnel de grotte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cave {
    /// Points de contrôle (x, y, z) en mètres, de l'entrée vers le fond.
    pub points: Vec<[f32; 3]>,
    /// Rayon du tunnel en mètres.
    pub radius: f32,
}

/// Longueur maximale d'une grotte (m).
const MAX_LENGTH: f32 = 10_000.0;

fn catmull_rom3(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

fn closest_on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let len2 = ab.length_squared();
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    a + ab * t
}

impl Cave {
    /// Vérifie points et rayon.
    ///
    /// # Errors
    /// Moins de 2 points ou rayon hors de 1 à 50 m.
    pub fn validate(&self) -> Result<(), TerrainError> {
        if self.points.len() < 2 {
            return Err(TerrainError::Invalid(format!(
                "grotte : {} point(s), au moins 2 attendus ([[x, y, z], …], de l'entrée vers le fond)",
                self.points.len()
            )));
        }
        if !(self.radius.is_finite() && (1.0..=50.0).contains(&self.radius)) {
            return Err(TerrainError::Invalid(format!(
                "rayon de grotte {} m invalide (de 1 à 50 m)",
                self.radius
            )));
        }
        let points = self.points.iter().map(|p| Vec3::from(*p));
        check_length("grotte", points, MAX_LENGTH)
    }

    /// Axe du tunnel échantillonné tous les `step` mètres.
    #[must_use]
    pub fn curve(&self, step: f32) -> Vec<Vec3> {
        let pts: Vec<Vec3> = self.points.iter().map(|p| Vec3::from(*p)).collect();
        let n = pts.len();
        if n < 2 {
            return pts;
        }
        let at = |k: isize| pts[k.clamp(0, n as isize - 1) as usize];
        let mut out = vec![pts[0]];
        for k in 0..n - 1 {
            let k = k as isize;
            let segs = ((at(k).distance(at(k + 1)) / step.max(0.1)).ceil() as usize).max(1);
            for s in 1..=segs {
                out.push(catmull_rom3(
                    at(k - 1),
                    at(k),
                    at(k + 1),
                    at(k + 2),
                    s as f32 / segs as f32,
                ));
            }
        }
        out
    }

    /// Distance de `p` à l'axe du tunnel.
    #[must_use]
    pub fn axis_distance(&self, p: Vec3) -> f32 {
        let c = self.curve(self.radius * 0.5);
        c.windows(2)
            .map(|w| p.distance(closest_on_segment(p, w[0], w[1])))
            .fold(f32::INFINITY, f32::min)
    }

    /// `true` si `p` est dans le vide du tunnel.
    #[must_use]
    pub fn contains(&self, p: Vec3) -> bool {
        self.axis_distance(p) < self.radius
    }

    /// Sol et plafond du tunnel à la verticale de (x, z), s'il passe là.
    #[must_use]
    pub fn floor_ceiling_at(&self, x: f32, z: f32) -> Option<(f32, f32)> {
        let c = self.curve(self.radius * 0.5);
        let q = Vec2::new(x, z);
        let mut best: Option<(f32, f32)> = None;
        for w in c.windows(2) {
            let (a, b) = (Vec2::new(w[0].x, w[0].z), Vec2::new(w[1].x, w[1].z));
            let ab = b - a;
            let len2 = ab.length_squared();
            let t = if len2 > 0.0 {
                ((q - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let d = q.distance(a + ab * t);
            if d < self.radius && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, w[0].y + (w[1].y - w[0].y) * t));
            }
        }
        best.map(|(d, y)| {
            let half = (self.radius * self.radius - d * d).sqrt();
            (y - half, y + half)
        })
    }

    /// Bornes (min, max) horizontales du tunnel, élargies du rayon.
    #[must_use]
    pub fn bounds_xz(&self) -> (Vec2, Vec2) {
        let mut lo = Vec2::splat(f32::MAX);
        let mut hi = Vec2::splat(f32::MIN);
        for p in self.curve(self.radius) {
            lo = lo.min(Vec2::new(p.x, p.z));
            hi = hi.max(Vec2::new(p.x, p.z));
        }
        (
            lo - Vec2::splat(self.radius * 1.5),
            hi + Vec2::splat(self.radius * 1.5),
        )
    }

    /// Marque dans `holes` les échantillons où la surface traverse le tunnel (entrée).
    /// Renvoie le nombre d'échantillons percés.
    pub fn punch_holes(&self, map: &Heightmap, holes: &mut [bool]) -> usize {
        let (lo, hi) = self.bounds_xz();
        let c = (lo + hi) * 0.5;
        let Some((i0, j0, i1, j1)) = map.sample_rect(c.x, c.y, (hi - lo).max_element() * 0.5)
        else {
            return 0;
        };
        let curve = self.curve(self.radius * 0.5);
        let mut count = 0;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p2 = map.sample_pos(i, j);
                let p = Vec3::new(p2.x, map.get(i as isize, j as isize), p2.y);
                let d = curve
                    .windows(2)
                    .map(|w| p.distance(closest_on_segment(p, w[0], w[1])))
                    .fold(f32::INFINITY, f32::min);
                // Devant l'entrée (avant le premier point) : pas de tunnel, pas de trou.
                let before = curve.len() >= 2 && (p - curve[0]).dot(curve[1] - curve[0]) < 0.0;
                if d < self.radius * 0.92 && !before {
                    let idx = j * map.cols() + i;
                    if !holes[idx] {
                        holes[idx] = true;
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Grotte placée automatiquement dans la pente la plus raide autour de `near` (rayon
    /// `search`), creusée vers l'amont sur `length` mètres.
    ///
    /// # Errors
    /// Aucune pente assez raide (> 20°) dans la zone.
    pub fn auto_place(
        map: &Heightmap,
        near: Vec2,
        search: f32,
        length: f32,
        radius: f32,
    ) -> Result<Self, TerrainError> {
        let Some((i0, j0, i1, j1)) = map.sample_rect(near.x, near.y, search) else {
            return Err(TerrainError::Invalid(format!(
                "grotte : la zone ({}, {}) ± {search} m est hors du terrain",
                near.x, near.y
            )));
        };
        let size = map.size();
        let origin = map.origin();
        let margin = length + radius * 4.0;
        let mut best: Option<(f32, usize, usize)> = None;
        let stride = ((radius / map.spacing()) as usize).max(1);
        for j in (j0..=j1).step_by(stride) {
            for i in (i0..=i1).step_by(stride) {
                let p = map.sample_pos(i, j);
                if p.x < origin.x + margin
                    || p.y < origin.y + margin
                    || p.x > origin.x + size.x - margin
                    || p.y > origin.y + size.y - margin
                {
                    continue;
                }
                // Pente moyenne sur le diamètre de l'entrée (évite le bruit fin).
                let n = map.normal_at(p.x, p.y);
                let ahead = Vec2::new(-n.x, -n.z).normalize_or_zero();
                let rise = map
                    .height_at(p.x + ahead.x * radius * 2.0, p.y + ahead.y * radius * 2.0)
                    - map.height_at(p.x - ahead.x * radius * 2.0, p.y - ahead.y * radius * 2.0);
                let slope = crate::exact::atan2(rise, radius * 4.0).to_degrees();
                // Le tunnel doit rester sous terre : le terrain continue de monter devant.
                let deep = map
                    .height_at(p.x + ahead.x * length * 0.6, p.y + ahead.y * length * 0.6)
                    - map.height_at(p.x, p.y);
                let score = slope.min(70.0) + deep.min(60.0) * 0.3;
                if slope > 20.0 && deep > radius * 2.0 && best.is_none_or(|(s, _, _)| score > s) {
                    best = Some((score, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else {
            return Err(TerrainError::Invalid(format!(
                "grotte : aucune pente assez raide (> 20°) avec du relief derrière autour de ({}, {}) ± {search} m ; ajoutez une montagne ou donnez les points du tunnel",
                near.x, near.y
            )));
        };
        let p = map.sample_pos(i, j);
        let n = map.normal_at(p.x, p.y);
        let dir = Vec2::new(-n.x, -n.z).normalize_or(Vec2::X);
        let side = Vec2::new(-dir.y, dir.x);
        let h = map.height_at(p.x, p.y);
        let entry = Vec3::new(
            p.x - dir.x * radius * 0.8,
            h + radius * 0.35,
            p.y - dir.y * radius * 0.8,
        );
        let points = (0..5)
            .map(|k| {
                let s = length * k as f32 / 4.0;
                let bend = crate::exact::sin(k as f32 * 1.3) * length * 0.08;
                let q = Vec2::new(entry.x, entry.z) + dir * s + side * bend * (k as f32 / 4.0);
                [q.x, entry.y - s * 0.06, q.y]
            })
            .collect();
        Ok(Self { points, radius })
    }

    /// Maillage en tube (faces vers l'intérieur), coordonnées monde, `segments` par anneau.
    #[must_use]
    pub fn tube_mesh(&self, segments: usize) -> TerrainMesh {
        let segments = segments.max(6);
        let mut axis = self.curve(self.radius * 0.6);
        let mut mesh = TerrainMesh::default();
        if axis.len() < 2 {
            return mesh;
        }
        // Collerette : le tube dépasse un peu de l'entrée pour border le trou du terrain.
        let out = (axis[0] - axis[1]).normalize_or(Vec3::X);
        axis.insert(0, axis[0] + out * self.radius * 0.6);
        let mut normal = Vec3::Y;
        let total: f32 = axis.windows(2).map(|w| w[0].distance(w[1])).sum();
        let mut along = 0.0;
        for (k, c) in axis.iter().enumerate() {
            let t = if k + 1 < axis.len() {
                axis[k + 1] - *c
            } else {
                *c - axis[k - 1]
            };
            let t = t.normalize_or(Vec3::X);
            // Transport parallèle : le repère ne tourne pas sur lui-même.
            normal = (normal - t * normal.dot(t)).normalize_or(Vec3::Z);
            let bi = t.cross(normal);
            if k > 0 {
                along += c.distance(axis[k - 1]);
            }
            for s in 0..=segments {
                let a = s as f32 / segments as f32 * std::f32::consts::TAU;
                let dir = normal * crate::exact::cos(a) + bi * crate::exact::sin(a);
                // Paroi irrégulière : rayon modulé, sol un peu aplati.
                let wobble = 1.0
                    + 0.08
                        * (crate::exact::sin(a * 3.0 + along * 0.21)
                            + crate::exact::cos(a * 5.0 - along * 0.13));
                let mut p = *c + dir * self.radius * wobble;
                p.y = p.y.max(c.y - self.radius * 0.7);
                mesh.positions.push(p.to_array());
                mesh.normals.push((-dir).to_array());
                mesh.uvs
                    .push([s as f32 / segments as f32, along / total.max(1.0) * 8.0]);
            }
        }
        let ring = (segments + 1) as u32;
        for k in 0..axis.len() as u32 - 1 {
            for s in 0..segments as u32 {
                let a = k * ring + s;
                let b = a + ring;
                mesh.indices
                    .extend_from_slice(&[a, a + 1, b, b, a + 1, b + 1]);
            }
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hill() -> Heightmap {
        let mut m = Heightmap::flat(Vec2::splat(400.0), 2.0, Vec2::splat(-200.0), 0.0).unwrap();
        for j in 0..m.rows() {
            for i in 0..m.cols() {
                let p = m.sample_pos(i, j);
                // Falaise orientée vers le sud (z > 0) : monte vers le nord.
                m.set(i, j, ((-p.y + 20.0) * 1.2).clamp(0.0, 150.0));
            }
        }
        m
    }

    #[test]
    fn auto_cave_goes_underground_and_punches_entrance() {
        let m = hill();
        let cave = Cave::auto_place(&m, Vec2::ZERO, 150.0, 80.0, 5.0).unwrap();
        cave.validate().unwrap();
        // Le fond est sous la surface, et le tunnel part vers le nord (vers l'amont).
        let end = Vec3::from(*cave.points.last().unwrap());
        assert!(end.y < m.height_at(end.x, end.z) - 10.0, "{end}");
        assert!(end.z < cave.points[0][2]);
        let mut holes = vec![false; m.cols() * m.rows()];
        assert!(cave.punch_holes(&m, &mut holes) > 0);
        let mid = Vec3::from(cave.points[2]);
        assert!(cave.contains(mid));
        let (floor, ceiling) = cave.floor_ceiling_at(mid.x, mid.z).unwrap();
        assert!(floor < mid.y && ceiling > mid.y);
        let tube = cave.tube_mesh(12);
        assert!(tube.indices.len() > 300);
        assert!(
            Cave::auto_place(
                &Heightmap::flat(Vec2::splat(400.0), 2.0, Vec2::ZERO, 0.0).unwrap(),
                Vec2::splat(200.0),
                100.0,
                50.0,
                5.0
            )
            .is_err()
        );
    }
}
