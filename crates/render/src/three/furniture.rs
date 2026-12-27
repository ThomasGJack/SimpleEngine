//! Pièces et meubles intégrés (phase 145) : de quoi monter et meubler une pièce sans aucun
//! fichier. Dimensions réelles en mètres, face avant vers +Z.
//!
//! L'origine dit où l'objet se pose : au milieu du dessous pour ce qui tient debout, au milieu du
//! dos pour ce qui s'accroche au mur (tableau, horloge).

use glam::Vec3;

use super::{MaterialData, MeshData, ModelData, Skeleton, Vertex3d};

/// Modèle de la bibliothèque : (nom pour `Model3d.model`, libellé, rangement).
pub const FURNITURE: [(&str, &str, &str); 23] = [
    ("@sol", "Sol 4 × 4 m", "pièce"),
    ("@mur", "Mur 2 m", "pièce"),
    ("@mur_porte", "Mur avec porte", "pièce"),
    ("@mur_fenetre", "Mur avec fenêtre", "pièce"),
    ("@table", "Table", "meuble"),
    ("@chaise", "Chaise", "meuble"),
    ("@canape", "Canapé", "meuble"),
    ("@fauteuil", "Fauteuil", "meuble"),
    ("@table_basse", "Table basse", "meuble"),
    ("@lit", "Lit", "meuble"),
    ("@chevet", "Table de chevet", "meuble"),
    ("@armoire", "Armoire", "meuble"),
    ("@commode", "Commode", "meuble"),
    ("@bureau", "Bureau", "meuble"),
    ("@etagere", "Étagère", "meuble"),
    ("@meuble_tv", "Meuble télé", "meuble"),
    ("@lampadaire", "Lampadaire", "décoration"),
    ("@lampe", "Lampe à poser", "décoration"),
    ("@tapis", "Tapis", "décoration"),
    ("@plante", "Plante", "décoration"),
    ("@tableau", "Tableau", "décoration"),
    ("@livres", "Livres", "décoration"),
    ("@television", "Télévision", "décoration"),
];

/// Matière d'une pièce de meuble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mat {
    Oak,
    Honey,
    Walnut,
    Paint,
    Plaster,
    Fabric,
    Linen,
    Metal,
    Black,
    Shade,
    Leaf,
    Terracotta,
    Red,
    Ochre,
    Blue,
}

impl Mat {
    fn data(self) -> MaterialData {
        // Couleurs linéaires.
        let (name, rgb, roughness, metallic, emissive) = match self {
            Self::Oak => ("chêne", [0.38, 0.22, 0.10], 0.55, 0.0, [0.0; 3]),
            Self::Honey => ("chêne miel", [0.33, 0.185, 0.082], 0.55, 0.0, [0.0; 3]),
            Self::Walnut => ("noyer", [0.12, 0.06, 0.03], 0.5, 0.0, [0.0; 3]),
            Self::Paint => ("peinture blanche", [0.76, 0.75, 0.71], 0.45, 0.0, [0.0; 3]),
            Self::Plaster => ("plâtre", [0.70, 0.67, 0.61], 0.95, 0.0, [0.0; 3]),
            Self::Fabric => ("tissu", [0.09, 0.17, 0.20], 0.95, 0.0, [0.0; 3]),
            Self::Linen => ("lin", [0.62, 0.57, 0.48], 0.95, 0.0, [0.0; 3]),
            Self::Metal => ("acier brossé", [0.56, 0.57, 0.58], 0.35, 1.0, [0.0; 3]),
            Self::Black => ("plastique noir", [0.015, 0.015, 0.017], 0.25, 0.0, [0.0; 3]),
            Self::Shade => ("abat-jour", [0.80, 0.72, 0.58], 0.9, 0.0, [0.9, 0.62, 0.32]),
            Self::Leaf => ("feuilles", [0.06, 0.20, 0.05], 0.7, 0.0, [0.0; 3]),
            Self::Terracotta => ("terre cuite", [0.42, 0.15, 0.07], 0.85, 0.0, [0.0; 3]),
            Self::Red => ("rouge", [0.36, 0.05, 0.04], 0.8, 0.0, [0.0; 3]),
            Self::Ochre => ("ocre", [0.55, 0.29, 0.06], 0.8, 0.0, [0.0; 3]),
            Self::Blue => ("bleu", [0.05, 0.12, 0.30], 0.8, 0.0, [0.0; 3]),
        };
        MaterialData {
            name: name.to_owned(),
            base_color: [rgb[0], rgb[1], rgb[2], 1.0],
            roughness,
            metallic,
            emissive,
            ..MaterialData::default()
        }
    }
}

/// Assemblage en cours : un maillage par matière.
struct Kit {
    parts: Vec<(Mat, MeshData)>,
}

impl Kit {
    fn new() -> Self {
        Self { parts: Vec::new() }
    }

    fn mesh(&mut self, mat: Mat) -> &mut MeshData {
        let index = self
            .parts
            .iter()
            .position(|(m, _)| *m == mat)
            .unwrap_or(self.parts.len());
        if index == self.parts.len() {
            let mesh = MeshData::empty(&mat.data().name, index);
            self.parts.push((mat, mesh));
        }
        &mut self.parts[index].1
    }

    /// Boîte posée à la hauteur `base.y`, centrée en x et z. Arêtes vives : un chanfrein de
    /// quelques millimètres scintille dès qu'on s'éloigne.
    fn block(&mut self, mat: Mat, base: [f32; 3], size: [f32; 3]) -> &mut Self {
        self.soft(mat, base, size, 0.0)
    }

    /// Boîte aux bords arrondis de `radius` mètres (coussins, matelas).
    fn soft(&mut self, mat: Mat, base: [f32; 3], size: [f32; 3], radius: f32) -> &mut Self {
        let half = Vec3::from(size) * 0.5;
        let center = Vec3::from(base) + Vec3::Y * half.y;
        self.mesh(mat).add_soft_box(center, half, radius);
        self
    }

    /// Cylindre ou cône vertical (rayon `r0` en bas, `r1` en haut).
    fn round(&mut self, mat: Mat, base: [f32; 3], r0: f32, r1: f32, height: f32) -> &mut Self {
        let mesh = self.mesh(mat);
        mesh.add_cone(Vec3::from(base), r0, r1, height, 28);
        mesh.add_disc(Vec3::from(base) + Vec3::Y * height, r1, 28);
        self
    }

    /// Quatre pieds identiques aux coins d'un rectangle `x × z`.
    fn legs(&mut self, mat: Mat, [x, z]: [f32; 2], width: f32, height: f32) -> &mut Self {
        for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let at = [sx * (x - width) * 0.5, 0.0, sz * (z - width) * 0.5];
            self.block(mat, at, [width, height, width]);
        }
        self
    }

    fn build(self, name: &str) -> ModelData {
        let (materials, meshes) = self.parts.into_iter().map(|(m, d)| (m.data(), d)).unzip();
        ModelData {
            notes: Vec::new(),
            lods: Vec::new(),
            origin: name.to_owned(),
            meshes,
            materials,
            images: Vec::new(),
            skeleton: Skeleton::default(),
        }
    }
}

/// Meuble nommé `name` (voir [`FURNITURE`]) ; `None` si le nom est inconnu.
pub(super) fn furniture(name: &str) -> Option<ModelData> {
    let mut k = Kit::new();
    match name {
        "@sol" => {
            // Lames de 20 cm, de deux tons.
            for i in 0..20 {
                let x = -1.9 + 0.2 * i as f32;
                let tone = if i % 2 == 0 { Mat::Oak } else { Mat::Honey };
                k.block(tone, [x, 0.0, 0.0], [0.2, 0.05, 4.0]);
            }
        }
        "@mur" => {
            k.block(Mat::Plaster, [0.0; 3], [2.0, 2.5, 0.1]);
            skirting(&mut k, 0.0, 2.0);
        }
        "@mur_porte" => {
            for side in [-1.0, 1.0] {
                k.block(Mat::Plaster, [side * 0.725, 0.0, 0.0], [0.55, 2.5, 0.1]);
                k.block(Mat::Paint, [side * 0.475, 0.0, 0.0], [0.05, 2.1, 0.13]);
                skirting(&mut k, side * 0.75, 0.5);
            }
            k.block(Mat::Plaster, [0.0, 2.1, 0.0], [0.9, 0.4, 0.1]);
            k.block(Mat::Paint, [0.0, 2.05, 0.0], [0.9, 0.05, 0.13]);
            k.block(Mat::Oak, [0.0, 0.01, 0.0], [0.9, 2.035, 0.04]);
            k.block(Mat::Metal, [0.36, 1.0, 0.045], [0.13, 0.025, 0.02]);
            k.block(Mat::Metal, [0.36, 1.0, -0.045], [0.13, 0.025, 0.02]);
        }
        "@mur_fenetre" => {
            k.block(Mat::Plaster, [0.0; 3], [2.0, 0.9, 0.1]);
            k.block(Mat::Plaster, [0.0, 2.1, 0.0], [2.0, 0.4, 0.1]);
            for side in [-1.0, 1.0] {
                k.block(Mat::Plaster, [side * 0.8, 0.9, 0.0], [0.4, 1.2, 0.1]);
                k.block(Mat::Paint, [side * 0.575, 0.9, 0.0], [0.05, 1.2, 0.12]);
            }
            k.block(Mat::Paint, [0.0, 0.88, 0.0], [1.26, 0.05, 0.2]);
            k.block(Mat::Paint, [0.0, 2.06, 0.0], [1.2, 0.05, 0.12]);
            k.block(Mat::Paint, [0.0, 0.9, 0.0], [0.05, 1.2, 0.06]);
            skirting(&mut k, 0.0, 2.0);
        }
        "@table" => {
            k.legs(Mat::Walnut, [1.5, 0.8], 0.06, 0.71);
            k.block(Mat::Walnut, [0.0, 0.63, 0.0], [1.4, 0.08, 0.7]);
            k.block(Mat::Walnut, [0.0, 0.71, 0.0], [1.6, 0.04, 0.9]);
        }
        "@chaise" => {
            k.legs(Mat::Oak, [0.42, 0.42], 0.04, 0.43);
            k.block(Mat::Oak, [0.0, 0.42, 0.0], [0.45, 0.03, 0.45]);
            k.soft(Mat::Linen, [0.0, 0.45, 0.01], [0.42, 0.035, 0.42], 0.015);
            for side in [-1.0, 1.0] {
                k.block(Mat::Oak, [side * 0.19, 0.43, -0.19], [0.04, 0.45, 0.04]);
            }
            k.block(Mat::Oak, [0.0, 0.60, -0.19], [0.36, 0.06, 0.025]);
            k.block(Mat::Oak, [0.0, 0.75, -0.19], [0.40, 0.12, 0.025]);
        }
        "@canape" => sofa(&mut k, 2.1, 2),
        "@fauteuil" => sofa(&mut k, 0.95, 1),
        "@table_basse" => {
            k.legs(Mat::Walnut, [1.0, 0.5], 0.05, 0.36);
            k.block(Mat::Walnut, [0.0, 0.36, 0.0], [1.1, 0.04, 0.6]);
            k.block(Mat::Walnut, [0.0, 0.14, 0.0], [0.95, 0.02, 0.45]);
        }
        "@lit" => {
            k.legs(Mat::Oak, [1.6, 2.0], 0.08, 0.2);
            k.block(Mat::Oak, [0.0, 0.18, 0.0], [1.66, 0.14, 2.06]);
            k.block(Mat::Oak, [0.0, 0.2, -1.03], [1.66, 0.85, 0.05]);
            k.soft(Mat::Paint, [0.0, 0.31, 0.0], [1.6, 0.22, 2.0], 0.05);
            k.soft(Mat::Fabric, [0.0, 0.45, 0.27], [1.68, 0.12, 1.5], 0.05);
            for side in [-1.0, 1.0] {
                k.soft(
                    Mat::Linen,
                    [side * 0.4, 0.52, -0.74],
                    [0.65, 0.14, 0.42],
                    0.065,
                );
            }
        }
        "@chevet" => {
            k.legs(Mat::Oak, [0.42, 0.37], 0.035, 0.15);
            k.block(Mat::Oak, [0.0, 0.15, 0.0], [0.45, 0.38, 0.4]);
            drawers(&mut k, Mat::Paint, [0.0, 0.17], [0.41, 0.34], [1, 2], 0.2);
        }
        "@armoire" => {
            k.block(Mat::Walnut, [0.0; 3], [1.16, 0.06, 0.55]);
            k.block(Mat::Paint, [0.0, 0.06, 0.0], [1.2, 1.94, 0.6]);
            drawers(&mut k, Mat::Paint, [0.0, 0.09], [1.16, 1.88], [2, 1], 0.3);
        }
        "@commode" => {
            k.legs(Mat::Oak, [0.95, 0.42], 0.045, 0.14);
            k.block(Mat::Oak, [0.0, 0.14, 0.0], [1.0, 0.68, 0.46]);
            drawers(&mut k, Mat::Paint, [0.0, 0.17], [0.95, 0.62], [2, 3], 0.23);
        }
        "@bureau" => {
            k.legs(Mat::Metal, [1.35, 0.65], 0.04, 0.71);
            k.block(Mat::Oak, [0.0, 0.71, 0.0], [1.4, 0.03, 0.7]);
            k.block(Mat::Paint, [0.44, 0.42, 0.0], [0.4, 0.29, 0.6]);
            drawers(&mut k, Mat::Oak, [0.44, 0.44], [0.37, 0.25], [1, 2], 0.3);
        }
        "@etagere" => {
            for side in [-1.0, 1.0] {
                k.block(Mat::Oak, [side * 0.385, 0.0, 0.0], [0.03, 1.8, 0.3]);
            }
            k.block(Mat::Oak, [0.0, 0.0, -0.145], [0.76, 1.8, 0.01]);
            for i in 0..5 {
                k.block(
                    Mat::Oak,
                    [0.0, 0.06 + 0.42 * i as f32, 0.0],
                    [0.75, 0.025, 0.29],
                );
            }
        }
        "@meuble_tv" => {
            k.legs(Mat::Metal, [1.5, 0.35], 0.03, 0.14);
            k.block(Mat::Walnut, [0.0, 0.14, 0.0], [1.6, 0.34, 0.4]);
            drawers(&mut k, Mat::Oak, [0.0, 0.16], [1.55, 0.3], [3, 1], 0.2);
        }
        "@lampadaire" => {
            k.round(Mat::Black, [0.0; 3], 0.15, 0.14, 0.025);
            k.round(Mat::Metal, [0.0, 0.025, 0.0], 0.012, 0.012, 1.4);
            k.round(Mat::Shade, [0.0, 1.35, 0.0], 0.22, 0.15, 0.28);
        }
        "@lampe" => {
            k.round(Mat::Terracotta, [0.0; 3], 0.075, 0.045, 0.2);
            k.round(Mat::Metal, [0.0, 0.2, 0.0], 0.01, 0.01, 0.06);
            k.round(Mat::Shade, [0.0, 0.24, 0.0], 0.14, 0.09, 0.18);
        }
        "@tapis" => {
            k.block(Mat::Linen, [0.0; 3], [2.0, 0.010, 1.4]);
            k.block(Mat::Red, [0.0; 3], [1.8, 0.012, 1.2]);
            k.block(Mat::Linen, [0.0; 3], [1.7, 0.014, 1.1]);
        }
        "@plante" => {
            k.round(Mat::Terracotta, [0.0; 3], 0.11, 0.15, 0.26);
            k.round(Mat::Walnut, [0.0, 0.26, 0.0], 0.02, 0.012, 0.35);
            let leaves = k.mesh(Mat::Leaf);
            for (x, y, z, r) in [
                (0.0, 0.85, 0.0, 0.22),
                (0.15, 0.68, 0.06, 0.16),
                (-0.14, 0.66, 0.08, 0.17),
                (0.02, 0.62, -0.15, 0.16),
            ] {
                leaves.add_blob(Vec3::new(x, y, z), Vec3::new(r, r * 0.8, r), 2);
            }
        }
        "@tableau" => {
            // Accroché : le dos est en z = 0, le milieu en y = 0.
            k.block(Mat::Walnut, [0.0, -0.3, 0.0125], [0.8, 0.6, 0.025]);
            k.block(Mat::Paint, [0.0, -0.27, 0.02], [0.74, 0.54, 0.015]);
            k.block(Mat::Blue, [0.0, -0.02, 0.022], [0.6, 0.22, 0.015]);
            k.block(Mat::Ochre, [0.0, -0.2, 0.022], [0.6, 0.18, 0.015]);
            k.block(Mat::Red, [0.14, 0.02, 0.024], [0.12, 0.12, 0.015]);
        }
        "@livres" => {
            let spines = [
                (Mat::Red, 0.035, 0.23),
                (Mat::Blue, 0.05, 0.25),
                (Mat::Linen, 0.025, 0.20),
                (Mat::Ochre, 0.04, 0.24),
                (Mat::Fabric, 0.045, 0.22),
                (Mat::Red, 0.03, 0.26),
                (Mat::Paint, 0.035, 0.21),
            ];
            let mut x = -spines.iter().map(|s| s.1).sum::<f32>() * 0.5;
            for (mat, width, height) in spines {
                k.block(
                    mat,
                    [x + width * 0.5, 0.0, 0.0],
                    [width - 0.002, height, 0.17],
                );
                x += width;
            }
        }
        "@television" => {
            k.block(Mat::Black, [0.0; 3], [0.5, 0.015, 0.22]);
            k.block(Mat::Black, [0.0, 0.015, -0.02], [0.08, 0.08, 0.03]);
            k.block(Mat::Black, [0.0, 0.08, 0.0], [1.2, 0.69, 0.035]);
        }
        _ => return None,
    }
    Some(k.build(name))
}

/// Plinthes des deux faces d'un mur.
fn skirting(k: &mut Kit, x: f32, width: f32) {
    k.block(Mat::Paint, [x, 0.0, 0.0], [width, 0.08, 0.124]);
}

/// Façades (`columns × rows`) et poignées, dans le rectangle `size` posé en `at` = [x, y].
fn drawers(k: &mut Kit, mat: Mat, at: [f32; 2], size: [f32; 2], grid: [u32; 2], front: f32) {
    let cell = [size[0] / grid[0] as f32, size[1] / grid[1] as f32];
    for column in 0..grid[0] {
        for row in 0..grid[1] {
            let x = at[0] - size[0] * 0.5 + cell[0] * (column as f32 + 0.5);
            let y = at[1] + cell[1] * row as f32;
            let face = [cell[0] - 0.01, cell[1] - 0.01, 0.02];
            k.block(mat, [x, y + 0.005, front], face);
            let handle = [x, y + cell[1] * 0.5, front + 0.018];
            // Une porte haute a une poignée verticale, un tiroir une poignée en largeur.
            let shape = if cell[1] > cell[0] {
                [0.015, 0.2, 0.02]
            } else {
                [(cell[0] * 0.3).min(0.16), 0.015, 0.02]
            };
            k.block(Mat::Metal, handle, shape);
        }
    }
}

/// Canapé ou fauteuil de `width` mètres, à `seats` places.
fn sofa(k: &mut Kit, width: f32, seats: u32) {
    k.legs(Mat::Walnut, [width - 0.1, 0.75], 0.05, 0.12);
    k.soft(Mat::Fabric, [0.0, 0.1, 0.0], [width, 0.2, 0.88], 0.04);
    k.soft(Mat::Fabric, [0.0, 0.2, -0.35], [width, 0.62, 0.2], 0.07);
    for side in [-1.0, 1.0] {
        let x = side * (width - 0.17) * 0.5;
        k.soft(Mat::Fabric, [x, 0.12, 0.02], [0.17, 0.5, 0.86], 0.06);
    }
    let place = (width - 0.34) / seats as f32;
    for i in 0..seats {
        let x = (i as f32 + 0.5) * place - (width - 0.34) * 0.5;
        let seat = [place - 0.01, 0.17, 0.66];
        k.soft(Mat::Fabric, [x, 0.28, 0.1], seat, 0.06);
        k.soft(
            Mat::Linen,
            [x, 0.44, -0.19],
            [place * 0.5, 0.32, 0.14],
            0.065,
        );
    }
}

impl MeshData {
    /// Boîte de demi-taille `half` dont les arêtes sont arrondies sur `radius` mètres.
    fn add_soft_box(&mut self, center: Vec3, half: Vec3, radius: f32) {
        let arcs = if radius > 0.0 { 3 } else { 0 };
        let radius = radius.min(half.min_element());
        let inner = half - radius;
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            // Lignes de la grille d'une face : l'arrondi d'un bord, le plat, l'autre arrondi.
            let lines = |a: usize| -> Vec<f32> {
                let arc = |i: usize| {
                    let t = i as f32 / arcs.max(1) as f32;
                    inner[a] + radius * (t * std::f32::consts::FRAC_PI_4).tan()
                };
                (0..=arcs)
                    .rev()
                    .map(|i| -arc(i))
                    .chain((0..=arcs).map(arc))
                    .collect()
            };
            let (us, vs) = (lines(u), lines(v));
            for side in [-1.0_f32, 1.0] {
                let start = self.vertices.len() as u32;
                for (i, &pv) in vs.iter().enumerate() {
                    for (j, &pu) in us.iter().enumerate() {
                        let mut p = Vec3::ZERO;
                        p[axis] = side * half[axis];
                        p[u] = pu;
                        p[v] = pv;
                        let core = p.clamp(-inner, inner);
                        let mut facing = Vec3::ZERO;
                        facing[axis] = side;
                        let normal = (p - core).normalize_or(facing);
                        self.vertices.push(Vertex3d {
                            position: (center + core + normal * radius).to_array(),
                            normal: normal.to_array(),
                            uv: [
                                j as f32 / (us.len() - 1) as f32,
                                i as f32 / (vs.len() - 1) as f32,
                            ],
                        });
                    }
                }
                let row = us.len() as u32;
                for i in 0..vs.len() as u32 - 1 {
                    for j in 0..row - 1 {
                        let a = start + i * row + j;
                        let (b, c, d) = (a + 1, a + row, a + row + 1);
                        // Sens anti-horaire vu de l'extérieur.
                        if side > 0.0 {
                            self.indices.extend([a, b, d, a, d, c]);
                        } else {
                            self.indices.extend([a, d, b, a, c, d]);
                        }
                    }
                }
            }
        }
    }

    /// Disque horizontal tourné vers le haut.
    fn add_disc(&mut self, center: Vec3, radius: f32, sides: u32) {
        let start = self.vertices.len() as u32;
        let mut push = |p: Vec3, uv: [f32; 2]| {
            self.vertices.push(Vertex3d {
                position: p.to_array(),
                normal: [0.0, 1.0, 0.0],
                uv,
            });
        };
        push(center, [0.5, 0.5]);
        for i in 0..sides {
            let (s, c) = (i as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
            let p = center + Vec3::new(c, 0.0, s) * radius;
            push(p, [0.5 + c * 0.5, 0.5 + s * 0.5]);
        }
        for i in 0..sides {
            let next = (i + 1) % sides;
            self.indices
                .extend([start, start + 1 + next, start + 1 + i]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn furniture_is_life_sized_and_stands_on_the_floor() {
        for (name, _, _) in FURNITURE {
            let model = ModelData::builtin(name).unwrap();
            let (lo, hi) = model.bounds().unwrap();
            let size = hi - lo;
            assert!(
                size.max_element() <= 4.01 && size.max_element() > 0.2,
                "{name} {size}"
            );
            assert!((lo.x + hi.x).abs() < 0.02, "{name} centré : {lo} {hi}");
            if name == "@tableau" {
                assert!(lo.z.abs() < 1e-3 && (lo.y + hi.y).abs() < 1e-3, "{lo} {hi}");
            } else {
                assert!(lo.y.abs() < 1e-3, "{name} posé : {lo}");
            }
            assert!(
                model.triangle_count() < 20_000,
                "{name} {}",
                model.triangle_count()
            );
        }
    }

    #[test]
    fn faces_point_the_same_way_as_their_normals() {
        for (name, _, _) in FURNITURE {
            let model = ModelData::builtin(name).unwrap();
            for mesh in &model.meshes {
                for tri in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| &mesh.vertices[i as usize]);
                    let p = [a, b, c].map(|v| Vec3::from(v.position));
                    let face = (p[1] - p[0]).cross(p[2] - p[0]);
                    let normal = [a, b, c].iter().map(|v| Vec3::from(v.normal)).sum::<Vec3>();
                    assert!(
                        face.length() < 1e-7 || face.dot(normal) > 0.0,
                        "{name} {} {p:?}",
                        mesh.name
                    );
                }
            }
        }
    }
}
