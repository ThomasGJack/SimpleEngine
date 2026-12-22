//! Modèles intégrés au moteur, utilisables sans fichier : `@sapin`, `@arbre`, `@cube`, `@plan`,
//! `@sphere`, `@cylindre`, `@cone`, `@planete_bleue`, `@planete_grise`, et les meubles de [`super::furniture`].
//! Pratiques pour l'IA (forêt de test en une ligne) et pour les tests.

use std::f32::consts::TAU;

use glam::Vec3;

use super::furniture::{self, FURNITURE};
use super::{MaterialData, MeshData, ModelData, Vertex3d};

/// Noms des modèles intégrés acceptés par [`ModelData::builtin`].
pub const BUILTIN_MODELS: [&str; 33] = {
    let mut names = ["@sapin"; 33];
    names[1] = "@arbre";
    names[2] = "@feuillu";
    names[3] = "@cube";
    names[4] = "@plan";
    names[5] = "@sphere";
    names[6] = "@cylindre";
    names[7] = "@cone";
    names[8] = "@planete_bleue";
    names[9] = "@planete_grise";
    let mut i = 0;
    while i < FURNITURE.len() {
        names[10 + i] = FURNITURE[i].0;
        i += 1;
    }
    names
};

impl ModelData {
    /// Modèle intégré nommé `name` (voir [`BUILTIN_MODELS`]) ; `None` si le nom est inconnu.
    #[must_use]
    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            "@sapin" => Some(Self::pine_tree()),
            "@arbre" => Some(Self::broadleaf_tree()),
            "@feuillu" => Some(Self::detailed_tree()),
            "@cube" => Some(Self::cube(1.0, [0.8, 0.8, 0.8, 1.0])),
            "@plan" => Some(Self::plane(1.0, [0.8, 0.8, 0.8, 1.0])),
            "@sphere" => Some(Self::sphere(1.0, [0.8, 0.8, 0.8, 1.0])),
            "@cylindre" => Some(Self::tapered("@cylindre", 0.5)),
            "@cone" => Some(Self::tapered("@cone", 0.0)),
            "@planete_bleue" => Some(super::planet::planet(name, true)),
            "@planete_grise" => Some(super::planet::planet(name, false)),
            _ => furniture::furniture(name),
        }
    }

    /// Cylindre ou cône de 1 m de haut et de diamètre, centré sur l'origine, faces fermées.
    fn tapered(name: &str, top: f32) -> Self {
        const SIDES: u32 = 48;
        let mut mesh = MeshData::empty(&name[1..], 0);
        mesh.add_cone(Vec3::NEG_Y * 0.5, 0.5, top, 1.0, SIDES);
        for (y, radius, up) in [(-0.5, 0.5, -1.0f32), (0.5, top, 1.0)] {
            if radius <= 0.0 {
                continue;
            }
            let center = mesh.vertices.len() as u32;
            let mut point = |x: f32, z: f32| {
                mesh.vertices.push(Vertex3d {
                    position: [x * radius, y, z * radius],
                    normal: [0.0, up, 0.0],
                    uv: [x * 0.5 + 0.5, z * 0.5 + 0.5],
                });
            };
            point(0.0, 0.0);
            for i in 0..=SIDES {
                let (s, c) = (i as f32 / SIDES as f32 * TAU).sin_cos();
                point(c, s);
            }
            for i in 1..=SIDES {
                let (a, b) = if up > 0.0 { (i + 1, i) } else { (i, i + 1) };
                mesh.indices.extend([center, center + a, center + b]);
            }
        }
        Self::single_mesh(name, mesh, [0.8, 0.8, 0.8, 1.0])
    }

    fn single_mesh(name: &str, mesh: MeshData, color: [f32; 4]) -> Self {
        Self {
            origin: name.to_owned(),
            meshes: vec![mesh],
            materials: vec![MaterialData {
                name: name.to_owned(),
                base_color: color,
                ..MaterialData::default()
            }],
            images: Vec::new(),
            skeleton: super::Skeleton::default(),
        }
    }

    /// Sapin low-poly d'environ 8 m : tronc + trois cônes de feuillage.
    #[must_use]
    pub fn pine_tree() -> Self {
        let mut trunk = MeshData::empty("tronc", 0);
        trunk.add_cone(Vec3::ZERO, 0.28, 0.18, 2.2, 10);
        let mut leaves = MeshData::empty("feuillage", 1);
        for (y, r, h) in [(1.4, 2.2, 3.0), (3.2, 1.7, 2.8), (4.9, 1.15, 3.0)] {
            leaves.add_cone(Vec3::new(0.0, y, 0.0), r, 0.0, h, 14);
        }
        Self::two_materials("@sapin", trunk, leaves, [0.10, 0.32, 0.12, 1.0])
    }

    /// Feuillu low-poly d'environ 7 m : tronc + couronne en icosphère aplatie.
    #[must_use]
    pub fn broadleaf_tree() -> Self {
        let mut trunk = MeshData::empty("tronc", 0);
        trunk.add_cone(Vec3::ZERO, 0.32, 0.22, 3.2, 10);
        let mut crown = MeshData::empty("couronne", 1);
        crown.add_blob(Vec3::new(0.0, 4.6, 0.0), Vec3::new(2.6, 2.2, 2.6), 3);
        Self::two_materials("@arbre", trunk, crown, [0.16, 0.40, 0.10, 1.0])
    }

    /// Phase 73 : feuillu en vraie géométrie (~23 000 triangles : tronc, branches, feuilles
    /// une à une), pour Maille Sylve.
    #[must_use]
    pub fn detailed_tree() -> Self {
        let tree = super::maille::tree_mesh(&super::maille::TreeSettings::default());
        let mut trunk = MeshData::empty("tronc", 0);
        let mut leaves = MeshData::empty("feuilles", 1);
        let bark = tree.vertices.first().map(|v| v.color);
        for tri in tree.indices.as_chunks::<3>().0 {
            let first = &tree.vertices[tri[0] as usize];
            let target = if Some(first.color) == bark {
                &mut trunk
            } else {
                &mut leaves
            };
            for &i in tri {
                let v = &tree.vertices[i as usize];
                target.indices.push(target.vertices.len() as u32);
                target.vertices.push(super::Vertex3d {
                    position: v.position,
                    normal: v.normal,
                    uv: [0.0, 0.0],
                });
            }
        }
        Self::two_materials("@feuillu", trunk, leaves, [0.20, 0.42, 0.12, 1.0])
    }

    fn two_materials(origin: &str, trunk: MeshData, leaves: MeshData, green: [f32; 4]) -> Self {
        Self {
            origin: origin.to_owned(),
            meshes: vec![trunk, leaves],
            materials: vec![
                MaterialData {
                    name: "écorce".to_owned(),
                    base_color: [0.30, 0.18, 0.09, 1.0],
                    roughness: 0.9,
                    ..MaterialData::default()
                },
                MaterialData {
                    name: "feuilles".to_owned(),
                    base_color: green,
                    roughness: 0.8,
                    ..MaterialData::default()
                },
            ],
            images: Vec::new(),
            skeleton: super::Skeleton::default(),
        }
    }
}

impl MeshData {
    pub(super) fn empty(name: &str, material: usize) -> Self {
        Self {
            name: name.to_owned(),
            vertices: Vec::new(),
            indices: Vec::new(),
            material,
            skin: Vec::new(),
            morph_targets: Vec::new(),
        }
    }

    /// Tronc de cône vertical (rayon `r0` en bas, `r1` en haut), facettes à normales lisses.
    pub(super) fn add_cone(&mut self, base: Vec3, r0: f32, r1: f32, height: f32, sides: u32) {
        let slope = (r0 - r1) / height;
        let start = self.vertices.len() as u32;
        for i in 0..=sides {
            let a = i as f32 / sides as f32 * TAU;
            let (s, c) = a.sin_cos();
            let normal = Vec3::new(c, slope, s).normalize();
            for (r, y) in [(r0, 0.0), (r1, height)] {
                self.vertices.push(Vertex3d {
                    position: (base + Vec3::new(c * r, y, s * r)).to_array(),
                    normal: normal.to_array(),
                    uv: [i as f32 / sides as f32, if y == 0.0 { 1.0 } else { 0.0 }],
                });
            }
        }
        for i in 0..sides {
            let a = start + i * 2;
            // Sens anti-horaire vu de l'extérieur.
            self.indices.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
        // Disque du bas (fermeture du feuillage vu d'en dessous).
        let center = self.vertices.len() as u32;
        self.vertices.push(Vertex3d {
            position: base.to_array(),
            normal: [0.0, -1.0, 0.0],
            uv: [0.5, 0.5],
        });
        for i in 0..sides {
            let a = start + i * 2;
            self.indices.extend([center, a, a + 2]);
        }
    }

    /// Icosphère subdivisée `level` fois et étirée par `radii` (normales lisses).
    pub(super) fn add_blob(&mut self, center: Vec3, radii: Vec3, level: u32) {
        let t = (1.0 + 5f32.sqrt()) / 2.0;
        let mut pts: Vec<Vec3> = [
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
        let mut faces: Vec<[u32; 3]> = vec![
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
        for _ in 0..level {
            let mut cache = std::collections::HashMap::new();
            let mut mid = |a: u32, b: u32, pts: &mut Vec<Vec3>| {
                *cache.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    pts.push(((pts[a as usize] + pts[b as usize]) * 0.5).normalize());
                    (pts.len() - 1) as u32
                })
            };
            let mut next = Vec::with_capacity(faces.len() * 4);
            for [a, b, c] in faces {
                let ab = mid(a, b, &mut pts);
                let bc = mid(b, c, &mut pts);
                let ca = mid(c, a, &mut pts);
                next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            faces = next;
        }
        let start = self.vertices.len() as u32;
        for (i, p) in pts.iter().enumerate() {
            // Petit relief pseudo-aléatoire pour casser la sphère parfaite.
            let bump = 1.0 + 0.08 * ((i as f32 * 12.9898).sin() * 43_758.547).fract();
            self.vertices.push(Vertex3d {
                position: (center + *p * radii * bump).to_array(),
                normal: (*p / radii).normalize().to_array(),
                uv: [0.5 + p.x * 0.5, 0.5 - p.y * 0.5],
            });
        }
        for [a, b, c] in faces {
            self.indices.extend([start + a, start + b, start + c]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_exist_and_unknown_is_none() {
        for name in BUILTIN_MODELS {
            let model = ModelData::builtin(name).unwrap();
            assert!(model.triangle_count() > 0, "{name}");
        }
        assert!(ModelData::builtin("@licorne").is_none());
        let (lo, hi) = ModelData::pine_tree().bounds().unwrap();
        assert!(lo.y >= -0.01 && hi.y > 7.0, "{lo} {hi}");
    }

    #[test]
    fn sphere_faces_point_outward() {
        let sphere = ModelData::sphere(2.0, [1.0; 4]);
        let mesh = &sphere.meshes[0];
        for tri in mesh.indices.chunks(3) {
            let [a, b, c] =
                [tri[0], tri[1], tri[2]].map(|i| Vec3::from(mesh.vertices[i as usize].position));
            let n = (b - a).cross(c - a);
            assert!(n.length() > 0.0 && n.dot(a + b + c) > 0.0, "{a} {b} {c}");
        }
    }

    #[test]
    fn cone_faces_point_outward() {
        let tree = ModelData::pine_tree();
        let mesh = &tree.meshes[0];
        let tri = &mesh.indices[0..3];
        let [a, b, c] =
            [tri[0], tri[1], tri[2]].map(|i| Vec3::from(mesh.vertices[i as usize].position));
        let n = (b - a).cross(c - a);
        let center = (a + b + c) / 3.0;
        assert!(n.dot(Vec3::new(center.x, 0.0, center.z)) > 0.0);
    }
}
