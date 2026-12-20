//! Géométrie de repos d'un vêtement : sommets soudés, arêtes, charnières de flexion,
//! matrices de repos, et listes d'adjacence (CSR) qui remplacent les additions atomiques
//! flottantes absentes de WGSL : chaque sommet rassemble les contributions de ses faces.

use std::collections::HashMap;

use glam::{DVec3, Vec3};

use crate::ClothError;

/// Liste d'adjacence compacte : éléments de `ptr[i]..ptr[i + 1]` dans `items`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Csr {
    /// Débuts (taille n + 1).
    pub ptr: Vec<u32>,
    /// Éléments.
    pub items: Vec<u32>,
}

impl Csr {
    fn build(n: usize, pairs: &[(u32, u32)]) -> Self {
        let mut counts = vec![0u32; n + 1];
        for &(row, _) in pairs {
            counts[row as usize + 1] += 1;
        }
        for i in 0..n {
            counts[i + 1] += counts[i];
        }
        let mut fill = counts.clone();
        let mut items = vec![0u32; pairs.len()];
        for &(row, item) in pairs {
            items[fill[row as usize] as usize] = item;
            fill[row as usize] += 1;
        }
        Self { ptr: counts, items }
    }

    /// Éléments de la ligne `i`.
    #[must_use]
    pub fn row(&self, i: usize) -> &[u32] {
        let (a, b) = (self.ptr[i] as usize, self.ptr[i + 1] as usize);
        &self.items[a..b]
    }
}

/// Vêtement prêt à simuler.
#[derive(Debug, Clone, PartialEq)]
pub struct ClothModel {
    /// Nom (messages).
    pub name: String,
    /// Positions de repos des sommets simulés (soudés), en mètres.
    pub rest: Vec<Vec3>,
    /// Triangles.
    pub faces: Vec<[u32; 3]>,
    /// Arêtes uniques (min, max).
    pub edges: Vec<[u32; 2]>,
    /// Charnières : [opposé face A, opposé face B, arête partagée (2)], ordre de NeDO.
    pub hinges: Vec<[u32; 4]>,
    /// Longueur de repos de l'arête de chaque charnière.
    pub hinge_length: Vec<f32>,
    /// Inverse de la matrice de repos 2×2 de chaque face : (m00, m10, m01, m11).
    pub dm_inverse: Vec<[f32; 4]>,
    /// Aire de repos de chaque face (m²).
    pub area: Vec<f32>,
    /// Aire attribuée à chaque sommet (tiers des faces voisines).
    pub vertex_area: Vec<f32>,
    /// Sommets épinglés (suivent un os).
    pub pinned: Vec<bool>,
    /// Pour chaque sommet du maillage rendu : sommet simulé correspondant.
    pub render_map: Vec<u32>,
    /// Sommet → (face × 3 + coin).
    pub vertex_faces: Csr,
    /// Sommet → (charnière × 4 + rang).
    pub vertex_hinges: Csr,
    /// Voisins du graphe NeDO (arêtes dans les deux sens + le sommet lui-même).
    pub neighbors: Csr,
}

impl ClothModel {
    /// Construit le vêtement depuis un maillage rendu (`positions`, triangles `indices`).
    /// Les sommets confondus (coutures d'UV) sont soudés. `pinned(rest)` dit si un sommet
    /// soudé est attaché au corps.
    ///
    /// # Errors
    /// [`ClothError::Mesh`] : aucun triangle, triangle dégénéré, arête partagée par plus de
    /// deux triangles, indice hors limites.
    pub fn new(
        name: &str,
        positions: &[Vec3],
        indices: &[u32],
        pinned: impl Fn(Vec3) -> bool,
    ) -> Result<Self, ClothError> {
        let fail = |message: String| ClothError::Mesh {
            garment: name.to_owned(),
            message,
        };
        if indices.len() < 3 || !indices.len().is_multiple_of(3) {
            return Err(fail(format!(
                "{} indices : il faut des triangles (multiple de 3, au moins 3)",
                indices.len()
            )));
        }
        let mut weld: HashMap<[i64; 3], u32> = HashMap::new();
        let mut rest = Vec::new();
        let mut render_map = Vec::with_capacity(positions.len());
        for p in positions {
            let key = [p.x, p.y, p.z].map(|c| (f64::from(c) * 1e5).round() as i64);
            let id = *weld.entry(key).or_insert_with(|| {
                rest.push(*p);
                (rest.len() - 1) as u32
            });
            render_map.push(id);
        }
        let mut faces = Vec::with_capacity(indices.len() / 3);
        for tri in indices.as_chunks::<3>().0 {
            let mut f = [0u32; 3];
            for (k, &i) in tri.iter().enumerate() {
                f[k] = *render_map
                    .get(i as usize)
                    .ok_or_else(|| fail(format!("indice {i} pour {} sommets", positions.len())))?;
            }
            if f[0] == f[1] || f[1] == f[2] || f[0] == f[2] {
                continue;
            }
            faces.push(f);
        }
        let n = rest.len();
        let mut area = Vec::with_capacity(faces.len());
        let mut dm_inverse = Vec::with_capacity(faces.len());
        let mut vertex_area = vec![0.0f32; n];
        for (index, f) in faces.iter().enumerate() {
            let [a, b, c] = f.map(|i| rest[i as usize].as_dvec3());
            let first = b - a;
            let second = c - a;
            let cross = first.cross(second);
            let ar = 0.5 * cross.length();
            if ar <= 1e-12 {
                return Err(fail(format!("le triangle {index} a une aire nulle")));
            }
            let basis0 = first.normalize();
            let basis1 = cross.normalize().cross(basis0).normalize();
            // dm[r][c] = base_r · arête_c
            let (d00, d01) = (basis0.dot(first), basis0.dot(second));
            let (d10, d11) = (basis1.dot(first), basis1.dot(second));
            let det = d00 * d11 - d01 * d10;
            let inv = [d11 / det, -d10 / det, -d01 / det, d00 / det]; // (i00, i10, i01, i11)
            dm_inverse.push(inv.map(|x| x as f32));
            area.push(ar as f32);
            for &i in f {
                vertex_area[i as usize] += (ar / 3.0) as f32;
            }
        }
        // Arêtes et charnières.
        // Arête (min, max) → (face, premier sommet de l'arête dans la face, sommet opposé).
        type EdgeFaces = HashMap<(u32, u32), Vec<(usize, u32, u32)>>;
        let mut edge_faces: EdgeFaces = HashMap::new();
        for (fi, f) in faces.iter().enumerate() {
            for k in 0..3 {
                let (u, v) = (f[k], f[(k + 1) % 3]);
                edge_faces
                    .entry((u.min(v), u.max(v)))
                    .or_default()
                    .push((fi, u, f[(k + 2) % 3]));
            }
        }
        let mut keys: Vec<(u32, u32)> = edge_faces.keys().copied().collect();
        keys.sort_unstable();
        let mut edges = Vec::with_capacity(keys.len());
        let mut hinges = Vec::new();
        let mut hinge_length = Vec::new();
        for key in keys {
            let list = &edge_faces[&key];
            if list.len() > 2 {
                return Err(fail(format!(
                    "l'arête {}–{} appartient à {} triangles (2 au plus)",
                    key.0,
                    key.1,
                    list.len()
                )));
            }
            edges.push([key.0, key.1]);
            if let [(_, start, opp_a), (_, _, opp_b)] = list[..] {
                // Face A parcourt start → autre : (opp_a, start, autre) a l'orientation de A.
                let other = if start == key.0 { key.1 } else { key.0 };
                hinges.push([opp_a, opp_b, start, other]);
                hinge_length.push(rest[key.0 as usize].distance(rest[key.1 as usize]));
            }
        }
        let pinned_flags: Vec<bool> = rest.iter().map(|p| pinned(*p)).collect();
        let mut vf = Vec::new();
        for (fi, f) in faces.iter().enumerate() {
            for (k, &v) in f.iter().enumerate() {
                vf.push((v, (fi * 3 + k) as u32));
            }
        }
        let mut vh = Vec::new();
        for (hi, h) in hinges.iter().enumerate() {
            for (k, &v) in h.iter().enumerate() {
                vh.push((v, (hi * 4 + k) as u32));
            }
        }
        let mut nb: Vec<(u32, u32)> = (0..n as u32).map(|i| (i, i)).collect();
        for e in &edges {
            nb.push((e[0], e[1]));
            nb.push((e[1], e[0]));
        }
        Ok(Self {
            name: name.to_owned(),
            vertex_faces: Csr::build(n, &vf),
            vertex_hinges: Csr::build(n, &vh),
            neighbors: Csr::build(n, &nb),
            rest,
            faces,
            edges,
            hinges,
            hinge_length,
            dm_inverse,
            area,
            vertex_area,
            pinned: pinned_flags,
            render_map,
        })
    }

    /// Carré de tissu horizontal (plan XZ, à la hauteur `y`) de `size` m, `cells` × `cells`
    /// cellules ; `pin_corners` épingle les deux coins du bord −Z. Sert aux tests.
    ///
    /// # Errors
    /// Voir [`Self::new`] (n'arrive pas pour `cells` ≥ 1).
    pub fn square(size: f32, cells: u32, y: f32, pin_corners: bool) -> Result<Self, ClothError> {
        let n = cells + 1;
        let mut positions = Vec::new();
        for j in 0..n {
            for i in 0..n {
                positions.push(Vec3::new(
                    (i as f32 / cells as f32 - 0.5) * size,
                    y,
                    (j as f32 / cells as f32 - 0.5) * size,
                ));
            }
        }
        let mut indices = Vec::new();
        for j in 0..cells {
            for i in 0..cells {
                let a = j * n + i;
                indices.extend([a, a + n, a + 1, a + 1, a + n, a + n + 1]);
            }
        }
        let h = size * 0.5 - 1e-4;
        Self::new("carré", &positions, &indices, |p| {
            pin_corners && p.z <= -h && p.x.abs() >= h
        })
    }

    /// Nombre de sommets simulés.
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.rest.len()
    }

    /// Masse de chaque sommet (kg) pour une masse surfacique donnée.
    #[must_use]
    pub fn masses(&self, density: f32) -> Vec<f32> {
        self.vertex_area.iter().map(|a| a * density).collect()
    }

    /// Diagonale (raideur d'étirement seule) pour le préconditionneur du solveur classique.
    #[must_use]
    pub fn stretch_diagonal(&self, tri_ke: f32, tri_ka: f32) -> Vec<f32> {
        // μ + (μ + λ) : approximation de la raideur d'étirement.
        let k = 2.0 * f64::from(tri_ke) + f64::from(tri_ka);
        let mut out = vec![0.0f64; self.rest.len()];
        for ((f, m), ar) in self.faces.iter().zip(&self.dm_inverse).zip(&self.area) {
            let [m00, m10, m01, m11] = m.map(f64::from);
            // Carré de ∂F/∂x pour chaque coin (i, j, k) de la face.
            let coeff = [
                (m00 + m10).powi(2) + (m01 + m11).powi(2),
                m00 * m00 + m01 * m01,
                m10 * m10 + m11 * m11,
            ];
            for (corner, &v) in f.iter().enumerate() {
                out[v as usize] += f64::from(*ar) * k * coeff[corner];
            }
        }
        out.into_iter().map(|d| d as f32).collect()
    }

    /// Normales lissées des sommets simulés pour des positions données.
    #[must_use]
    pub fn normals(&self, x: &[Vec3]) -> Vec<Vec3> {
        let mut n = vec![DVec3::ZERO; x.len()];
        for f in &self.faces {
            let [a, b, c] = f.map(|i| x[i as usize].as_dvec3());
            let fnrm = (b - a).cross(c - a);
            for &i in f {
                n[i as usize] += fnrm;
            }
        }
        n.into_iter()
            .map(|v| v.normalize_or(DVec3::Y).as_vec3())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_topology() {
        let m = ClothModel::square(1.0, 4, 1.0, true).unwrap();
        assert_eq!(m.vertex_count(), 25);
        assert_eq!(m.faces.len(), 32);
        assert_eq!(m.edges.len(), 4 * 5 * 2 + 16);
        assert_eq!(m.hinges.len(), m.edges.len() - 16);
        assert_eq!(m.pinned.iter().filter(|p| **p).count(), 2);
        let total: f32 = m.vertex_area.iter().sum();
        assert!((total - 1.0).abs() < 1e-5);
        // Chaque sommet a au moins lui-même comme voisin.
        assert!((0..25).all(|i| m.neighbors.row(i).contains(&(i as u32))));
    }

    #[test]
    fn welds_duplicated_vertices() {
        let p = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::X,
            Vec3::Y,
            Vec3::new(1.0, 1.0, 0.0),
        ];
        let m = ClothModel::new("t", &p, &[0, 1, 2, 3, 5, 4], |_| false).unwrap();
        assert_eq!(m.vertex_count(), 4);
        assert_eq!(m.hinges.len(), 1);
        assert_eq!(m.render_map, vec![0, 1, 2, 1, 2, 3]);
    }
}
