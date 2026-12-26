//! Modèle 3D en mémoire : parties (maillage + matériau), squelette facultatif, formes de base.

use serde::{Deserialize, Serialize};

/// Maillage triangulé.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    /// Positions (mètres, Y vers le haut).
    pub positions: Vec<[f32; 3]>,
    /// Normales unitaires (une par sommet).
    pub normals: Vec<[f32; 3]>,
    /// Coordonnées de texture (vides tant que le dépliage UV n'est pas fait).
    pub uvs: Vec<[f32; 2]>,
    /// Triangles, 3 indices chacun.
    pub indices: Vec<u32>,
}

/// Matériau PBR simplifié (celui de glTF).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Material {
    /// Nom (rôle de style : `bois`, `feuillage`…).
    pub name: String,
    /// Couleur RGBA linéaire.
    pub base_color: [f32; 4],
    /// 0 = miroir, 1 = mat.
    pub roughness: f32,
    /// 0 = diélectrique, 1 = métal.
    pub metallic: f32,
    /// Lumière émise, RGB linéaire (0 : aucune).
    #[serde(default)]
    pub emissive: [f32; 3],
    /// Texture PNG facultative.
    #[serde(skip)]
    pub texture: Option<Vec<u8>>,
}

/// Une partie d'un modèle : un maillage et son matériau.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Nom (nœud glTF).
    pub name: String,
    /// Géométrie.
    pub mesh: Mesh,
    /// Matériau.
    pub material: Material,
}

/// Os d'un squelette.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    /// Nom (`hanches`, `tete`…).
    pub name: String,
    /// Parent (indice dans le squelette), `None` = racine.
    pub parent: Option<usize>,
    /// Position de la tête de l'os, dans le repère du modèle.
    pub head: [f32; 3],
    /// Position du bout de l'os.
    pub tail: [f32; 3],
}

/// Squelette et poids de peau : un os par sommet (peau rigide), ou quatre au plus (peau souple).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Skeleton {
    /// Os, parents avant enfants.
    pub bones: Vec<Bone>,
    /// Pour chaque partie, l'os de chaque sommet.
    pub joints: Vec<Vec<u16>>,
    /// Pour chaque partie, les quatre os de chaque sommet et leurs poids (somme 1). Vide : peau
    /// rigide, donnée par `joints`.
    pub blends: Vec<Vec<([u16; 4], [f32; 4])>>,
}

/// Modèle complet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    /// Nom.
    pub name: String,
    /// Parties.
    pub parts: Vec<Part>,
    /// Squelette (personnages).
    pub skeleton: Option<Skeleton>,
}

impl Mesh {
    /// Nombre de triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Ajoute `other` (indices décalés).
    pub fn append(&mut self, other: &Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        if other.uvs.len() == other.positions.len()
            && self.uvs.len() + other.uvs.len() == self.positions.len()
        {
            self.uvs.extend_from_slice(&other.uvs);
        } else {
            self.uvs.clear();
        }
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }

    /// Déplace, met à l'échelle puis tourne autour de Y (radians) : `p' = R(s·p) + t`.
    #[must_use]
    pub fn placed(mut self, translate: [f32; 3], scale: [f32; 3], yaw: f32) -> Self {
        let (s, c) = yaw.sin_cos();
        for p in &mut self.positions {
            let (x, y, z) = (p[0] * scale[0], p[1] * scale[1], p[2] * scale[2]);
            *p = [
                c * x + s * z + translate[0],
                y + translate[1],
                -s * x + c * z + translate[2],
            ];
        }
        for n in &mut self.normals {
            let (x, y, z) = (n[0] / scale[0], n[1] / scale[1], n[2] / scale[2]);
            *n = normalize([c * x + s * z, y, -s * x + c * z]);
        }
        self
    }

    /// Tourne autour de l'axe X (`axis = 0`) ou Z (`axis = 2`), en radians, autour de
    /// l'origine.
    #[must_use]
    pub fn rotated(mut self, axis: usize, angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        let rot = |v: [f32; 3]| match axis {
            0 => [v[0], c * v[1] - s * v[2], s * v[1] + c * v[2]],
            2 => [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]],
            _ => [c * v[0] + s * v[2], v[1], -s * v[0] + c * v[2]],
        };
        for p in &mut self.positions {
            *p = rot(*p);
        }
        for n in &mut self.normals {
            *n = rot(*n);
        }
        self
    }

    /// Boîte englobante (min, max).
    #[must_use]
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        Some(
            self.positions
                .iter()
                .fold((first, first), |(mut lo, mut hi), p| {
                    for i in 0..3 {
                        lo[i] = lo[i].min(p[i]);
                        hi[i] = hi[i].max(p[i]);
                    }
                    (lo, hi)
                }),
        )
    }

    /// Recalcule des normales lisses (moyenne des faces).
    pub fn smooth_normals(&mut self) {
        let mut acc = vec![[0.0f32; 3]; self.positions.len()];
        for t in self.indices.as_chunks::<3>().0 {
            let n = face_normal(
                self.positions[t[0] as usize],
                self.positions[t[1] as usize],
                self.positions[t[2] as usize],
            );
            for &i in t {
                for k in 0..3 {
                    acc[i as usize][k] += n[k];
                }
            }
        }
        self.normals = acc.into_iter().map(normalize).collect();
    }
}

impl Model {
    /// Triangles au total.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|p| p.mesh.triangle_count()).sum()
    }

    /// Boîte englobante de toutes les parties.
    #[must_use]
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        self.parts
            .iter()
            .filter_map(|p| p.mesh.bounds())
            .reduce(|(a, b), (c, d)| {
                (
                    [a[0].min(c[0]), a[1].min(c[1]), a[2].min(c[2])],
                    [b[0].max(d[0]), b[1].max(d[1]), b[2].max(d[2])],
                )
            })
    }

    /// Ajoute `mesh` à la partie du matériau `material` (créée si besoin).
    pub fn add(&mut self, material: &Material, mesh: &Mesh) {
        if let Some(part) = self
            .parts
            .iter_mut()
            .find(|p| p.material.name == material.name)
        {
            part.mesh.append(mesh);
        } else {
            self.parts.push(Part {
                name: format!("{}_{}", self.name, material.name),
                mesh: mesh.clone(),
                material: material.clone(),
            });
        }
    }
}

pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

pub(crate) fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    normalize(cross(sub(b, a), sub(c, a)))
}

/// Formes de base, centrées sur l'origine (sauf indication), faces sortantes (sens trigo).
pub mod shapes {
    use std::f32::consts::TAU;

    use super::{Mesh, face_normal, normalize};

    /// Boîte de dimensions `size`, centrée.
    #[must_use]
    pub fn cuboid(size: [f32; 3]) -> Mesh {
        let [hx, hy, hz] = [size[0] / 2.0, size[1] / 2.0, size[2] / 2.0];
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            (
                [1.0, 0.0, 0.0],
                [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
            ),
            (
                [-1.0, 0.0, 0.0],
                [
                    [-hx, -hy, -hz],
                    [-hx, -hy, hz],
                    [-hx, hy, hz],
                    [-hx, hy, -hz],
                ],
            ),
            (
                [0.0, 1.0, 0.0],
                [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
            ),
            (
                [0.0, -1.0, 0.0],
                [
                    [-hx, -hy, -hz],
                    [hx, -hy, -hz],
                    [hx, -hy, hz],
                    [-hx, -hy, hz],
                ],
            ),
            (
                [0.0, 0.0, 1.0],
                [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
            ),
            (
                [0.0, 0.0, -1.0],
                [
                    [hx, -hy, -hz],
                    [-hx, -hy, -hz],
                    [-hx, hy, -hz],
                    [hx, hy, -hz],
                ],
            ),
        ];
        let mut m = Mesh::default();
        for (n, quad) in faces {
            let base = m.positions.len() as u32;
            m.positions.extend_from_slice(&quad);
            m.normals.extend_from_slice(&[n; 4]);
            m.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        m
    }

    /// Tronc de cône vertical de hauteur `h`, base au sol (y = 0), rayons `r0` (bas) et
    /// `r1` (haut), `seg` côtés, fermé. `r1 = 0` donne un cône.
    #[must_use]
    pub fn frustum(r0: f32, r1: f32, h: f32, seg: u32) -> Mesh {
        let seg = seg.max(3);
        let mut m = Mesh::default();
        let ring = |r: f32, y: f32, i: u32| {
            let a = TAU * i as f32 / seg as f32;
            [r * a.cos(), y, r * a.sin()]
        };
        // Côtés (sommets dupliqués : facettes nettes, style low poly).
        for i in 0..seg {
            let (a0, a1) = (ring(r0, 0.0, i), ring(r0, 0.0, i + 1));
            let (b0, b1) = (ring(r1, h, i), ring(r1, h, i + 1));
            let base = m.positions.len() as u32;
            let n = face_normal(a0, b1, a1);
            m.positions.extend_from_slice(&[a0, a1, b1, b0]);
            m.normals.extend_from_slice(&[n; 4]);
            if r1 > 0.0 {
                m.indices
                    .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
            } else {
                m.indices.extend_from_slice(&[base, base + 2, base + 1]);
            }
        }
        for (r, y, up) in [(r0, 0.0, false), (r1, h, true)] {
            if r <= 0.0 {
                continue;
            }
            let center = m.positions.len() as u32;
            let n = if up {
                [0.0, 1.0, 0.0]
            } else {
                [0.0, -1.0, 0.0]
            };
            m.positions.push([0.0, y, 0.0]);
            m.normals.push(n);
            for i in 0..seg {
                m.positions.push(ring(r, y, i));
                m.normals.push(n);
            }
            for i in 0..seg {
                let a = center + 1 + i;
                let b = center + 1 + (i + 1) % seg;
                if up {
                    m.indices.extend_from_slice(&[center, b, a]);
                } else {
                    m.indices.extend_from_slice(&[center, a, b]);
                }
            }
        }
        m
    }

    /// Cylindre vertical (base au sol).
    #[must_use]
    pub fn cylinder(r: f32, h: f32, seg: u32) -> Mesh {
        frustum(r, r, h, seg)
    }

    /// Sphère de rayon `r` centrée, `rings` × `seg` (normales lisses).
    #[must_use]
    pub fn sphere(r: f32, rings: u32, seg: u32) -> Mesh {
        let (rings, seg) = (rings.max(2), seg.max(3));
        let mut m = Mesh::default();
        for i in 0..=rings {
            let v = std::f32::consts::PI * i as f32 / rings as f32;
            for j in 0..=seg {
                let u = TAU * j as f32 / seg as f32;
                let n = normalize([v.sin() * u.cos(), v.cos(), v.sin() * u.sin()]);
                m.positions.push([r * n[0], r * n[1], r * n[2]]);
                m.normals.push(n);
            }
        }
        let w = seg + 1;
        for i in 0..rings {
            for j in 0..seg {
                let a = i * w + j;
                let b = a + w;
                m.indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
            }
        }
        m
    }

    /// Prisme triangulaire (toit à deux pans), base `w` × `d` au sol, faîte à `h`, le long de X.
    #[must_use]
    pub fn gable(w: f32, d: f32, h: f32) -> Mesh {
        let (hw, hd) = (w / 2.0, d / 2.0);
        let p = [
            [-hw, 0.0, hd],
            [hw, 0.0, hd],
            [hw, h, 0.0],
            [-hw, h, 0.0],
            [-hw, 0.0, -hd],
            [hw, 0.0, -hd],
        ];
        let mut m = Mesh::default();
        let mut quad = |a: usize, b: usize, c: usize, d: usize| {
            let base = m.positions.len() as u32;
            let n = face_normal(p[a], p[b], p[c]);
            m.positions.extend_from_slice(&[p[a], p[b], p[c], p[d]]);
            m.normals.extend_from_slice(&[n; 4]);
            m.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        };
        quad(0, 1, 2, 3);
        quad(5, 4, 3, 2);
        quad(4, 5, 1, 0);
        let mut tri = |a: usize, b: usize, c: usize| {
            let base = m.positions.len() as u32;
            let n = face_normal(p[a], p[b], p[c]);
            m.positions.extend_from_slice(&[p[a], p[b], p[c]]);
            m.normals.extend_from_slice(&[n; 3]);
            m.indices.extend_from_slice(&[base, base + 1, base + 2]);
        };
        tri(1, 5, 2);
        tri(4, 0, 3);
        m
    }
}
