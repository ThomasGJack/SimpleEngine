//! De la surface dépliée au maillage du jeu : sommets indexés, Y vers le haut, arêtes vives gardées.

use std::collections::HashMap;

use glam::Vec3;

use crate::chain::Level;

/// Au-delà de cet angle, deux faces voisines ne partagent pas leur normale (cosinus de 40°).
const CREASE: f32 = 0.766;

/// Maillage prêt pour un fichier de modèle.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    /// Positions, en mètres, Y vers le haut.
    pub positions: Vec<[f32; 3]>,
    /// Normales.
    pub normals: Vec<[f32; 3]>,
    /// Coordonnées de texture.
    pub uvs: Vec<[f32; 2]>,
    /// Triangles.
    pub indices: Vec<u32>,
}

impl Level {
    /// Maillage du niveau.
    #[must_use]
    pub fn mesh(&self) -> Mesh {
        let s = &self.surface;
        // Normale de chaque face, longue comme deux fois son aire.
        let flat: Vec<Vec3> = (0..s.faces.len())
            .map(|f| {
                let [a, b, c] = s.corners(f);
                (b - a).cross(c - a)
            })
            .collect();
        let mut around: Vec<Vec<u32>> = vec![Vec::new(); s.points.len()];
        for (f, t) in s.faces.iter().enumerate() {
            for v in t {
                around[*v as usize].push(f as u32);
            }
        }
        let up = |v: Vec3| [v.x, v.z, -v.y];
        let mut out = Mesh::default();
        let mut known: HashMap<(u32, [u32; 2], [i32; 3]), u32> = HashMap::new();
        for (f, t) in s.faces.iter().enumerate() {
            let own = flat[f].normalize_or_zero();
            for k in 0..3 {
                let sum: Vec3 = around[t[k] as usize]
                    .iter()
                    .map(|g| flat[*g as usize])
                    .filter(|n| n.normalize_or_zero().dot(own) > CREASE)
                    .sum();
                let normal =
                    sum.try_normalize()
                        .unwrap_or(if own == Vec3::ZERO { Vec3::Z } else { own });
                let uv = self.uv[f][k].to_array();
                let key = (
                    t[k],
                    uv.map(f32::to_bits),
                    (normal * 64.0).round().as_ivec3().to_array(),
                );
                let index = *known.entry(key).or_insert_with(|| {
                    out.positions.push(up(s.points[t[k] as usize]));
                    out.normals.push(up(normal));
                    out.uvs.push(uv);
                    out.positions.len() as u32 - 1
                });
                out.indices.push(index);
            }
        }
        out
    }
}
