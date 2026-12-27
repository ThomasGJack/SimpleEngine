//! Modèles intégrés au moteur, utilisables sans fichier : `@sapin`, `@arbre`, `@cube`, `@plan`,
//! `@sphere`, `@bouteille` (de gaz), `@cylindre`, `@cone`, `@planete_bleue`, `@planete_grise`,
//! les meubles de [`super::furniture`], les plantes et les animaux de [`super::wildlife`].
//! Pratiques pour l'IA (forêt de test en une ligne) et pour les tests.

use std::f32::consts::TAU;

use glam::Vec3;

use super::furniture::{self, FURNITURE};
use super::wildlife::{WILDLIFE, wildlife};
use super::{MaterialData, MeshData, ModelData, Vertex3d};

/// Noms des modèles intégrés acceptés par [`ModelData::builtin`].
pub const BUILTIN_MODELS: [&str; 52] = {
    let mut names = ["@sapin"; 52];
    names[1] = "@arbre";
    names[2] = "@feuillu";
    names[3] = "@cube";
    names[4] = "@plan";
    names[5] = "@sphere";
    names[6] = "@bouteille";
    names[7] = "@cylindre";
    names[8] = "@cone";
    names[9] = "@planete_bleue";
    names[10] = "@planete_grise";
    let mut i = 0;
    while i < FURNITURE.len() {
        names[11 + i] = FURNITURE[i].0;
        i += 1;
    }
    let mut i = 0;
    while i < WILDLIFE.len() {
        names[11 + FURNITURE.len() + i] = WILDLIFE[i].0;
        i += 1;
    }
    names
};

/// Triangles d'une forme fournie avec le moteur (« @cube »).
#[must_use]
pub fn builtin_shape(name: &str) -> Option<Vec<[Vec3; 3]>> {
    let model = ModelData::builtin(name)?;
    let mut out = Vec::new();
    for mesh in &model.meshes {
        let at = |i: u32| {
            mesh.vertices
                .get(i as usize)
                .map_or(Vec3::NAN, |v| Vec3::from(v.position))
        };
        out.extend(mesh.indices.as_chunks::<3>().0.iter().map(|t| t.map(at)));
    }
    Some(out)
}

/// Cube rose vif dessiné à la place d'un modèle introuvable.
pub const MISSING_MODEL: &str = "@introuvable";

impl ModelData {
    /// Modèle intégré nommé `name` (voir [`BUILTIN_MODELS`]) ; `None` si le nom est inconnu.
    #[must_use]
    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            "@sapin" => Some(Self::pine_tree()),
            "@arbre" => Some(Self::broadleaf_tree()),
            "@feuillu" => Some(Self::detailed_tree()),
            "@cube" => Some(Self::cube(1.0, [0.8, 0.8, 0.8, 1.0])),
            "@plan" | "@plane" => Some(Self::plane(1.0, [0.8, 0.8, 0.8, 1.0])),
            "@sphere" => Some(Self::sphere(1.0, [0.8, 0.8, 0.8, 1.0])),
            // Remplace un modèle introuvable ; absent de la liste, car personne ne le choisit.
            MISSING_MODEL => Some(Self::cube(1.0, [1.0, 0.0, 0.8, 1.0])),
            "@bouteille" => Some(Self::turned(name, &gas_bottle())),
            "@cylindre" | "@cylinder" => Some(Self::cylinder(0.5, 1.0, 48, [0.8, 0.8, 0.8, 1.0])),
            "@cone" => Some(Self::cone()),
            "@planete_bleue" => Some(super::planet::planet(name, true)),
            "@planete_grise" => Some(super::planet::planet(name, false)),
            _ => (furniture::furniture(name))
                .or_else(|| wildlife(name))
                // Poses d'un oiseau ou d'un poisson : le client les enchaîne.
                .or_else(|| super::flocking::flocking(name))
                // Morceaux de corde : personne ne les choisit, le client les met bout à bout.
                .or_else(|| super::cordage::cordage(name))
                // Pièces de machine : leur nom porte leurs mesures.
                .or_else(|| super::machinery::machinery(name)),
        }
    }

    /// Cône de 1 m de haut et de diamètre, centré sur l'origine, pointe en haut.
    fn cone() -> Self {
        let mut mesh = MeshData::empty("cone", 0);
        mesh.add_cone(Vec3::NEG_Y * 0.5, 0.5, 0.0, 1.0, 48);
        Self::single("@cone", mesh.vertices, mesh.indices, [0.8, 0.8, 0.8, 1.0])
    }

    /// Cylindre vertical fermé, centré sur l'origine.
    #[must_use]
    pub fn cylinder(radius: f32, height: f32, sides: u32, color: [f32; 4]) -> Self {
        let sides = sides.max(3);
        let mut mesh = MeshData::empty("cylindre", 0);
        let base = Vec3::new(0.0, -height * 0.5, 0.0);
        mesh.add_cone(base, radius, radius, height, sides);
        // `add_cone` ne ferme que le bas : le haut, tourné vers +Y.
        let center = mesh.vertices.len() as u32;
        mesh.vertices.push(Vertex3d {
            position: [0.0, height * 0.5, 0.0],
            normal: [0.0, 1.0, 0.0],
            uv: [0.5, 0.5],
        });
        for i in 0..=sides {
            let (s, c) = (i as f32 / sides as f32 * TAU).sin_cos();
            for (normal, y) in [(1.0, height * 0.5), (-1.0, -height * 0.5)] {
                mesh.vertices.push(Vertex3d {
                    position: [c * radius, y, s * radius],
                    normal: [0.0, normal, 0.0],
                    uv: [0.5 + 0.5 * c, 0.5 + 0.5 * s],
                });
            }
        }
        for i in 0..sides {
            let a = center + 1 + i * 2;
            mesh.indices.extend([center, a + 2, a]);
        }
        Self::single("@cylindre", mesh.vertices, mesh.indices, color)
    }

    /// Sapin low-poly d'environ 8 m : tronc + trois cônes de feuillage.
    #[must_use]
    pub fn pine_tree() -> Self {
        let mut trunk = MeshData::empty("tronc", 0);
        trunk.add_cone(Vec3::ZERO, 0.28, 0.18, 2.2, 10);
        let mut leaves = MeshData::empty("feuillage", 1);
        let cones = [(1.4f32, 2.2f32, 3.0f32), (3.2, 1.7, 2.8), (4.9, 1.15, 3.0)];
        for (y, r, h) in cones {
            leaves.add_cone(Vec3::new(0.0, y, 0.0), r, 0.0, h, 14);
        }
        // Le reste du bois est caché par le feuillage : on ne le voit que sur un arbre brûlé.
        let top = Vec3::new(0.0, 7.5, 0.0);
        super::wildlife::stem(&mut trunk, Vec3::new(0.0, 2.1, 0.0), top, 0.18, 0.02, 6);
        for i in 0..16u8 {
            let y = 1.9 + 0.32 * f32::from(i);
            let wide = (cones.iter())
                .filter(|(base, _, h)| (*base..base + h).contains(&y))
                .map(|(base, r, h)| r * (1.0 - (y - base) / h))
                .fold(0.0, f32::max);
            let (s, c) = (f32::from(i) * 2.4).sin_cos();
            let from = Vec3::new(0.0, y, 0.0);
            let to = from + Vec3::new(c, 0.08, s) * wide * 0.8;
            super::wildlife::stem(&mut trunk, from, to, 0.045, 0.012, 3);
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

    /// Solide de révolution autour de Y ; chaque bande a ses propres normales.
    fn turned(name: &str, bands: &[Vec<Ring>]) -> Self {
        const SIDES: u32 = 48;
        let mut mesh = MeshData::empty(name, 0);
        for band in bands {
            let start = mesh.vertices.len() as u32;
            for ring in band {
                for i in 0..=SIDES {
                    let u = i as f32 / SIDES as f32;
                    let (s, c) = (u * TAU).sin_cos();
                    mesh.vertices.push(Vertex3d {
                        position: [ring.at[0] * s, ring.at[1], ring.at[0] * c],
                        normal: [ring.normal[0] * s, ring.normal[1], ring.normal[0] * c],
                        uv: [u, 0.5 - ring.at[1]],
                    });
                }
            }
            for (row, pair) in band.windows(2).enumerate() {
                for i in 0..SIDES {
                    let a = start + row as u32 * (SIDES + 1) + i;
                    let b = a + SIDES + 1;
                    // Sur l'axe, un des deux triangles n'a pas de surface.
                    if pair[0].at[0] > 0.0 {
                        mesh.indices.extend([a, a + 1, b + 1]);
                    }
                    if pair[1].at[0] > 0.0 {
                        mesh.indices.extend([a, b + 1, b]);
                    }
                }
            }
        }
        Self {
            origin: name.to_owned(),
            meshes: vec![mesh],
            materials: vec![MaterialData {
                name: "métal".to_owned(),
                base_color: [0.8, 0.8, 0.8, 1.0],
                roughness: 0.5,
                ..MaterialData::default()
            }],
            images: Vec::new(),
            skeleton: super::Skeleton::default(),
            notes: Vec::new(),
            lods: Vec::new(),
        }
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
            notes: Vec::new(),
            lods: Vec::new(),
        }
    }
}

/// Tour d'un solide de révolution : (rayon, hauteur) et sa normale dans le même plan.
struct Ring {
    at: [f32; 2],
    normal: [f32; 2],
}

/// Disque plat, vers le haut (`up`) ou le bas.
fn disc(radius: f32, y: f32, up: bool) -> Vec<Ring> {
    let normal = [0.0, if up { 1.0 } else { -1.0 }];
    let ends = if up { [radius, 0.0] } else { [0.0, radius] };
    ends.map(|r| Ring { at: [r, y], normal }).into()
}

/// Paroi droite de `a` à `b`, du bas vers le haut.
fn wall(a: [f32; 2], b: [f32; 2]) -> Vec<Ring> {
    let normal = glam::Vec2::new(b[1] - a[1], a[0] - b[0]).normalize();
    [a, b]
        .map(|at| Ring {
            at,
            normal: normal.to_array(),
        })
        .into()
}

/// Quart d'ellipse, du bas (`from`) vers le haut (`to`), en degrés depuis l'horizontale.
fn curve(center: [f32; 2], radii: [f32; 2], from: f32, to: f32) -> Vec<Ring> {
    const STEPS: u8 = 12;
    (0..=STEPS)
        .map(|i| {
            let angle = from + (to - from) * f32::from(i) / f32::from(STEPS);
            let (s, c) = angle.to_radians().sin_cos();
            let normal = glam::Vec2::new(c / radii[0], s / radii[1]).normalize();
            Ring {
                at: [center[0] + radii[0] * c, center[1] + radii[1] * s],
                normal: normal.to_array(),
            }
        })
        .collect()
}

/// Bouteille de gaz debout, dans une boîte de 1 m : fond arrondi, épaule bombée et col.
fn gas_bottle() -> Vec<Vec<Ring>> {
    vec![
        disc(0.36, -0.5, false),
        curve([0.36, -0.45], [0.14, 0.05], -90.0, 0.0),
        wall([0.5, -0.45], [0.5, 0.31]),
        curve([0.12, 0.31], [0.38, 0.13], 0.0, 90.0),
        wall([0.12, 0.43], [0.12, 0.49]),
        curve([0.11, 0.49], [0.01, 0.01], 0.0, 90.0),
        disc(0.11, 0.5, true),
    ]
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
            detail: Vec::new(),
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
        for (word, name) in [("@plane", "@plan"), ("@cylinder", "@cylindre")] {
            let model = ModelData::builtin(word).unwrap();
            assert_eq!(
                model.triangle_count(),
                ModelData::builtin(name).unwrap().triangle_count()
            );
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
    fn turned_models_fill_a_unit_box_and_face_outward() {
        for name in ["@bouteille", "@cylindre"] {
            let model = ModelData::builtin(name).unwrap();
            let (lo, hi) = model.bounds().unwrap();
            assert!(lo.distance(Vec3::splat(-0.5)) < 1e-3, "{name} {lo}");
            assert!(hi.distance(Vec3::splat(0.5)) < 1e-3, "{name} {hi}");
            let mesh = &model.meshes[0];
            for tri in mesh.indices.chunks(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| &mesh.vertices[i as usize]);
                let at = |v: &Vertex3d| Vec3::from(v.position);
                let face = (at(b) - at(a)).cross(at(c) - at(a));
                let normal = [a, b, c].map(|v| Vec3::from(v.normal)).iter().sum::<Vec3>();
                assert!(face.dot(normal) > 0.0, "{name} {face} {normal}");
            }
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
