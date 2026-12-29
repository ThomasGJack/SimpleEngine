//! Cartes d'une matière glTF au-delà de la couleur : relief, occlusion, rugosité, métal,
//! émission, couleurs de sommets, vernis, verre et découpe.
//!
//! Les tangentes suivent la convention de MikkTSpace, celle de Blender : une carte de relief
//! calculée dans Blender donne le même relief ici. Un fichier qui apporte ses tangentes les
//! garde.

use std::collections::HashMap;

use glam::{DMat3, DVec3, Mat3, Mat4, Vec2, Vec3};

use super::living::Nature;
use super::model::{MeshData, ModelData, Vertex3d};
use crate::ImageData;

/// Maillage qui peut concentrer la lumière ([`MeshData::bend`]), dans son repère.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bend {
    /// Faces arrondies ; sinon à facettes, comme un prisme : le métal n'y concentre rien.
    pub curved: bool,
    pub center: Vec3,
    pub radius: f32,
    /// Demi-côtés de la boîte qui le contient.
    half: Vec3,
    volume: f32,
    /// Plus grandes faces planes : direction et aire.
    faces: [(Vec3, f32); LARGE_FACES],
    /// Reste de la surface : somme des aires, puis des aires par le carré de chaque axe de la normale.
    rest: (f32, Vec3),
}

impl Bend {
    /// Rayon de l'objet étiré de `scale`, et part de sa surface qui dévie la lumière : tout sauf ses deux
    /// plus grandes faces parallèles, soit la tranche d'un éclat de vitre. `None` si l'étirement en fait
    /// une vitre ou une coque mince. Une vitre est souvent un cube aplati.
    pub fn stretched(&self, scale: Vec3) -> Option<(f32, f32)> {
        let scale = scale.abs();
        let grown = scale.x * scale.y * scale.z;
        // Aire d'une face étirée : `det(S) · |S⁻¹ n|`.
        let (mut largest, mut area) = (0.0_f32, 0.0_f32);
        for (n, own) in self.faces {
            let own = own * grown * (n / scale).length();
            largest = largest.max(own);
            area += own;
        }
        let (rest, squares) = self.rest;
        area += grown * (rest * (squares / (scale * scale)).element_sum()).sqrt();
        let radius = self.reach(scale);
        let bends = area.is_finite()
            && area > 0.0
            && radius.is_finite()
            && largest < PANE_SHARE * area
            && 2.0 * self.volume * grown / area > THIN_SHELL * radius;
        bends.then(|| (radius, 1.0 - largest / area))
    }

    /// Axes locaux de l'objet étiré de `scale`, s'il est une plaque rectangulaire : les deux longs, puis
    /// l'épaisseur, chacun de la longueur du demi-côté.
    pub fn plate(&self, scale: Vec3) -> Option<[Vec3; 3]> {
        if self.curved {
            return None;
        }
        let half = self.half * scale.abs();
        let thin = if half.x <= half.y && half.x <= half.z {
            0
        } else if half.y <= half.z {
            1
        } else {
            2
        };
        let (u, v) = ((thin + 1) % 3, (thin + 2) % 3);
        // La plus grande face remplit la boîte : ni disque, ni triangle, ni cadre.
        let face = 8.0 * self.half[u] * self.half[v];
        let full = (self.faces.iter())
            .any(|(n, own)| n[thin].abs() > 0.9998 && *own > 0.98 * face && *own < 1.02 * face);
        let sides = 8.0 * (half[u] + half[v]) * half[thin];
        let wide = 8.0 * half[u] * half[v];
        let axis = |k: usize| Vec3::AXES[k] * self.half[k];
        (full && wide > 0.0 && wide >= PANE_SHARE * (wide + sides))
            .then(|| [axis(u), axis(v), axis(thin)])
    }

    /// Rayon de la boule qui contient l'objet étiré de `scale`, vitre comprise.
    pub fn reach(&self, scale: Vec3) -> f32 {
        let scale = scale.abs();
        (self.radius * scale.max_element()).min((self.half * scale).length())
    }
}

/// Part de la surface qui doit être arrondie.
const CURVED_SHARE: f32 = 0.05;
/// Au-dessus de cette part, deux grandes faces parallèles font une vitre.
const PANE_SHARE: f32 = 0.7;
/// Épaisseur moyenne, en rayons, sous laquelle une coque ne dévie presque rien (pare-brise).
const THIN_SHELL: f32 = 0.01;
/// Directions de faces comptées au plus.
const MOST_FACES: usize = 64;
/// Faces gardées pour juger l'objet étiré : une vitre n'en a qu'une grande.
const LARGE_FACES: usize = 6;

/// Écart à une surface fermée (part de son aire) à partir duquel un maillage est ouvert.
const OPEN_SHARE: f64 = 0.02;

/// Façon de poser une image : jeu de coordonnées, puis déplacement, rotation et échelle
/// (extension `KHR_texture_transform`, nœud « Mapping » de Blender).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvPlace {
    /// Jeu de coordonnées du maillage (0 ou 1).
    pub set: u32,
    /// Coordonnée u de l'image : `row_u · (u, v, 1)`.
    pub row_u: [f32; 3],
    /// Coordonnée v de l'image : `row_v · (u, v, 1)`.
    pub row_v: [f32; 3],
}

impl Default for UvPlace {
    fn default() -> Self {
        Self {
            set: 0,
            row_u: [1.0, 0.0, 0.0],
            row_v: [0.0, 1.0, 0.0],
        }
    }
}

impl UvPlace {
    /// Déplacement, rotation (radians) et échelle, dans l'ordre de `KHR_texture_transform`.
    #[must_use]
    pub fn new(set: u32, offset: [f32; 2], rotation: f32, scale: [f32; 2]) -> Self {
        let (sin, cos) = rotation.sin_cos();
        Self {
            set,
            row_u: [cos * scale[0], sin * scale[1], offset[0]],
            row_v: [-sin * scale[0], cos * scale[1], offset[1]],
        }
    }

    /// Coordonnées dans l'image.
    #[must_use]
    pub fn apply(&self, uv: [f32; 2]) -> [f32; 2] {
        let at = |r: [f32; 3]| r[0] * uv[0] + r[1] * uv[1] + r[2];
        [at(self.row_u), at(self.row_v)]
    }

    pub(crate) fn rows(&self) -> [[f32; 4]; 2] {
        let [a, b, c] = self.row_u;
        let [d, e, f] = self.row_v;
        [[a, b, c, self.set as f32], [d, e, f, 0.0]]
    }
}

/// Image d'une matière et sa pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureMap {
    /// Indice dans [`ModelData::images`].
    pub image: usize,
    /// Pose sur le maillage.
    pub place: UvPlace,
}

/// Ce que devient l'alpha de la couleur.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum AlphaMode {
    /// Selon le reste de la matière (comportement d'avant les cartes).
    #[default]
    Plain,
    /// Pixel absent sous ce seuil (feuilles, cheveux en cartes, grilles).
    Cut(f32),
    /// Mélangé avec ce qui est derrière.
    Blend,
}

/// Cartes et réglages d'une matière en plus de sa couleur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialMaps {
    /// Pose de la texture de couleur.
    pub color_place: UvPlace,
    /// Relief (normal map, vert vers le haut).
    pub normal: Option<TextureMap>,
    /// Force du relief.
    pub normal_scale: f32,
    /// Occlusion (rouge), rugosité (vert) et métal (bleu).
    pub surface: Option<TextureMap>,
    /// La rugosité et le métal viennent de `surface` (multipliés par ceux de la matière).
    pub has_roughness: bool,
    /// Force de l'occlusion lue dans `surface` (0 = absente).
    pub occlusion: f32,
    /// Émission, multipliée par celle de la matière.
    pub emissive: Option<TextureMap>,
    /// Vernis (0 à 1) et sa rugosité.
    pub coat: f32,
    /// Rugosité du vernis.
    pub coat_roughness: f32,
    /// Part de lumière qui traverse (verre).
    pub transmission: f32,
    /// Indice de réfraction.
    pub ior: f32,
    /// Usage de l'alpha.
    pub alpha: AlphaMode,
    /// Couleur affichée telle quelle, sans lumière (`KHR_materials_unlit`).
    pub unlit: bool,
    /// Sol vu de près : grain fin calculé sans image (0 = aucun, 1 = terre ou herbe). Fichier
    /// glTF : nombre `se_ground` dans les `extras` de la matière.
    pub ground: f32,
    /// Peau, œil, poils ou dents (phase 193). Fichier glTF : `extras.se_nature` de la matière.
    pub nature: Nature,
    /// Feuille mince : part de la lumière reçue par une face qui ressort par l'autre (0 = aucune,
    /// 1 = feuille ordinaire). Fichier glTF : nombre `se_leaf` dans les `extras` de la matière.
    pub leaf: f32,
    /// Vrai creux : profondeur du point le plus bas, en part du côté de l'image `surface`, dont
    /// l'alpha donne la hauteur (blanc : au ras du maillage). 0 : aucun. Fichier glTF : nombre
    /// `se_relief` dans les `extras` de la matière.
    pub relief: f32,
    /// Motif plus fin qu'un pixel dès qu'on s'éloigne (trame d'une étoffe) : la texture est lue
    /// dans ses images réduites, sans quoi elle dessine des ondulations.
    pub fine: bool,
}

impl Default for MaterialMaps {
    fn default() -> Self {
        Self {
            color_place: UvPlace::default(),
            normal: None,
            normal_scale: 1.0,
            surface: None,
            has_roughness: false,
            occlusion: 0.0,
            emissive: None,
            coat: 0.0,
            coat_roughness: 0.0,
            transmission: 0.0,
            ior: 1.5,
            alpha: AlphaMode::Plain,
            unlit: false,
            ground: 0.0,
            nature: Nature::None,
            leaf: 0.0,
            relief: 0.0,
            fine: false,
        }
    }
}

impl MaterialMaps {
    /// Cette matière demande le shader complet (cartes, vernis, verre, découpe).
    #[must_use]
    pub fn is_active(&self) -> bool {
        // Le grain du sol et la trame fine n'en demandent pas un plus lourd.
        *self
            != Self {
                ground: self.ground,
                fine: self.fine,
                ..Self::default()
            }
    }

    /// Dessinée avec les objets transparents.
    #[must_use]
    pub fn see_through(&self) -> bool {
        self.transmission > 0.0 || self.alpha == AlphaMode::Blend
    }

    /// Profondeur du creux affichable, en part du côté de l'image. Une matière découpée, mélangée
    /// ou transparente n'en a pas : ses bords et son ombre suivent le maillage.
    #[must_use]
    pub fn hollow(&self) -> f32 {
        let solid = self.alpha == AlphaMode::Plain && self.transmission <= 0.0 && !self.unlit;
        if solid && self.surface.is_some() && self.relief.is_finite() {
            self.relief.clamp(0.0, Self::DEEPEST)
        } else {
            0.0
        }
    }

    /// Plus grande valeur utile de `relief`.
    pub const DEEPEST: f32 = 0.2;

    /// Seuil de découpe de l'ombre ; `None` : ombre pleine.
    pub(crate) fn shadow_cut(&self) -> Option<f32> {
        match self.alpha {
            AlphaMode::Plain => None,
            AlphaMode::Cut(at) => Some(at),
            AlphaMode::Blend => Some(0.5),
        }
    }
}

/// Données d'un sommet pour les cartes, compactées pour le GPU.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DetailVertex {
    /// Tangente : octaèdre sur 2 × 15 bits, puis le sens de la bitangente (bit 30).
    pub tangent: u32,
    /// Couleur du sommet : racine carrée sur 4 × 8 bits.
    pub color: u32,
    /// Second jeu de coordonnées.
    pub uv: [f32; 2],
}

impl DetailVertex {
    /// Compacte un sommet ; `sign` : sens de la bitangente, `color` linéaire.
    #[must_use]
    pub fn new(tangent: Vec3, sign: f32, color: [f32; 4], uv: [f32; 2]) -> Self {
        Self {
            tangent: pack_tangent(tangent, sign),
            color: u32::from_le_bytes(
                color.map(|c| (c.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8),
            ),
            uv,
        }
    }

    /// Tangente unitaire et sens de la bitangente.
    #[must_use]
    pub fn tangent(&self) -> (Vec3, f32) {
        let part = |v: u32| (v & 0x7fff) as f32 / 16383.0 - 1.0;
        let (x, y) = (part(self.tangent), part(self.tangent >> 15));
        let z = 1.0 - x.abs() - y.abs();
        let fold = (-z).max(0.0);
        let v = Vec3::new(x - fold.copysign(x), y - fold.copysign(y), z);
        let sign = if self.tangent >> 30 & 1 == 1 {
            -1.0
        } else {
            1.0
        };
        (v.normalize_or(Vec3::X), sign)
    }

    /// Couleur linéaire du sommet.
    #[must_use]
    pub fn color(&self) -> [f32; 4] {
        self.color
            .to_le_bytes()
            .map(|c| (f32::from(c) / 255.0).powi(2))
    }
}

fn pack_tangent(t: Vec3, sign: f32) -> u32 {
    let t = t / (t.x.abs() + t.y.abs() + t.z.abs()).max(1e-20);
    let (x, y) = if t.z < 0.0 {
        (
            (1.0 - t.y.abs()).copysign(t.x),
            (1.0 - t.x.abs()).copysign(t.y),
        )
    } else {
        (t.x, t.y)
    };
    let part = |v: f32| ((v.clamp(-1.0, 1.0) + 1.0) * 16383.0).round() as u32;
    part(x) | (part(y) << 15) | (u32::from(sign < 0.0) << 30)
}

/// Étendue des courbures gardées dans l'opacité des sommets de peau (1/m) ; `BEND_RANGE` de
/// `living_pbr.wgsl`.
const BEND_RANGE: f32 = 400.0;

/// Courbure moyenne en chaque sommet (1/m) : positive sur une bosse, inverse du rayon sur une
/// boule. La peau d'un nez ou d'une paupière laisse mieux ressortir la lumière qu'une peau plate.
fn bends(vertices: &[Vertex3d], indices: &[u32]) -> Vec<f32> {
    let mut places: HashMap<[u32; 3], usize> = HashMap::new();
    let same: Vec<usize> = vertices
        .iter()
        .map(|v| {
            let next = places.len();
            *places.entry(v.position.map(f32::to_bits)).or_insert(next)
        })
        .collect();
    let mut sums = vec![(0.0f32, 0.0f32); places.len()];
    for t in indices.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (a, b) = (a as usize, b as usize);
            let (Some(p), Some(q)) = (vertices.get(a), vertices.get(b)) else {
                continue;
            };
            let along = Vec3::from(p.position) - Vec3::from(q.position);
            let turn = Vec3::from(p.normal) - Vec3::from(q.normal);
            let far = along.length_squared();
            if far < 1e-12 {
                continue;
            }
            for i in [same[a], same[b]] {
                sums[i].0 += turn.dot(along) / far;
                sums[i].1 += 1.0;
            }
        }
    }
    same.iter()
        .map(|&i| sums[i].0 / sums[i].1.max(1.0))
        .collect()
}

/// Attributs facultatifs d'un maillage lus dans le fichier.
#[derive(Debug, Default)]
pub(crate) struct ExtraAttributes {
    pub tangents: Option<Vec<[f32; 4]>>,
    pub colors: Option<Vec<[f32; 4]>>,
    pub uv1: Option<Vec<[f32; 2]>>,
}

/// Une perpendiculaire quelconque, pour un sommet sans tangente.
fn any_tangent(n: Vec3) -> Vec3 {
    n.normalize_or(Vec3::Y).any_orthonormal_vector()
}

/// Tangentes à la façon de MikkTSpace : par coin, direction du u de l'image dans le plan de
/// la normale, pondérée par l'angle du coin, réunie entre les coins de même position,
/// normale et coordonnées. Un sommet partagé par deux moitiés en miroir est dédoublé : renvoie
/// aussi, pour chaque sommet ajouté, le sommet dont il est la copie.
fn compute_tangents(
    vertices: &[Vertex3d],
    uvs: &[[f32; 2]],
    indices: &mut [u32],
) -> (Vec<(Vec3, f32)>, Vec<u32>) {
    // Coins identiques réunis, même s'ils sont écrits plusieurs fois dans le fichier.
    let mut weld: HashMap<[u32; 8], u32> = HashMap::new();
    let shared: Vec<u32> = vertices
        .iter()
        .zip(uvs)
        .enumerate()
        .map(|(i, (v, uv))| {
            let [px, py, pz] = v.position.map(|x| (x + 0.0).to_bits());
            let [nx, ny, nz] = v.normal.map(|x| (x + 0.0).to_bits());
            let [u, w] = uv.map(|x| (x + 0.0).to_bits());
            *weld
                .entry([px, py, pz, nx, ny, nz, u, w])
                .or_insert(i as u32)
        })
        .collect();
    // Somme par sens : [0] normal, [1] miroir.
    let mut sums = vec![[Vec3::ZERO; 2]; vertices.len()];
    let mut mirrored = Vec::with_capacity(indices.len() / 3);
    for tri in indices.as_chunks::<3>().0 {
        let p = tri.map(|i| Vec3::from(vertices[i as usize].position));
        let t = tri.map(|i| Vec2::from(uvs[i as usize]));
        let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
        let (d1, d2) = (t[1] - t[0], t[2] - t[0]);
        let det = d1.perp_dot(d2);
        // glTF compte v vers le bas : une image à l'endroit a un déterminant négatif.
        let flip = det > 0.0;
        mirrored.push(flip);
        if det == 0.0 || !det.is_finite() {
            continue;
        }
        let along = (e1 * d2.y - e2 * d1.y) * det.signum();
        for k in 0..3 {
            let v = shared[tri[k] as usize] as usize;
            let n = Vec3::from(vertices[v].normal);
            let flat = |d: Vec3| (d - n * n.dot(d)).normalize_or_zero();
            let (a, b) = (flat(p[(k + 1) % 3] - p[k]), flat(p[(k + 2) % 3] - p[k]));
            let angle = a.dot(b).clamp(-1.0, 1.0).acos();
            sums[v][usize::from(flip)] += flat(along) * angle;
        }
    }
    let sum_of = |i: usize, flip: bool| sums[shared[i] as usize][usize::from(flip)];
    let mut chosen: Vec<Option<bool>> = vec![None; vertices.len()];
    let mut copies = Vec::new();
    let mut copy_of: HashMap<u32, u32> = HashMap::new();
    for (tri, &flip) in indices.as_chunks_mut::<3>().0.iter_mut().zip(&mirrored) {
        for i in tri {
            match chosen[*i as usize] {
                None => chosen[*i as usize] = Some(flip),
                Some(side) if side != flip => {
                    let source = *i;
                    *i = *copy_of.entry(source).or_insert_with(|| {
                        copies.push(source);
                        (vertices.len() + copies.len() - 1) as u32
                    });
                }
                Some(_) => {}
            }
        }
    }
    let finish = |i: usize, flip: bool| {
        let n = Vec3::from(vertices[i].normal);
        let t = sum_of(i, flip).normalize_or(any_tangent(n));
        (t, if flip { -1.0 } else { 1.0 })
    };
    let mut out: Vec<(Vec3, f32)> = (0..vertices.len())
        .map(|i| finish(i, chosen[i].unwrap_or(false)))
        .collect();
    out.extend(copies.iter().map(|&source| {
        let i = source as usize;
        finish(i, !chosen[i].unwrap_or(false))
    }));
    (out, copies)
}

/// Part de sa surface qu'une vitre plate tourne dans un même sens, au moins : le reste est sa tranche.
const FLAT_SHARE: f32 = 0.9;

/// Lot 33 : sens des faces d'un maillage plat ([`MeshData::flat_glass`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum FlatGlass {
    /// Cube centré, que son objet peut aplatir : la face se lit au point touché.
    Cube,
    /// Feuille ou vitre mince : la normale de ses deux grandes faces.
    Sheet(Vec3),
}

impl FlatGlass {
    /// Bits lus par `face_lets` (`transmission.wgsl`) : 2 feuille, 3 cube, 4 à 11 indice, 12 à 31
    /// normale en octaèdre.
    pub(crate) fn flags(self, ior: f32) -> u32 {
        let ior = ((ior - 1.0) * 128.0).round().clamp(0.0, 255.0) as u32;
        match self {
            Self::Cube => 8 | ior << 4,
            Self::Sheet(n) => {
                let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-20);
                let folded = |a: f32, b: f32| (1.0 - b.abs()).copysign(a);
                let (x, y) = if n.z < 0.0 {
                    (folded(n.x, n.y), folded(n.y, n.x))
                } else {
                    (n.x, n.y)
                };
                let bits = |v: f32| ((v + 1.0) * 511.0).round().clamp(0.0, 1022.0) as u32;
                4 | ior << 4 | bits(x) << 12 | bits(y) << 22
            }
        }
    }
}

impl MeshData {
    /// Remplit [`MeshData::detail`] pour la matière `maps`. Peut dédoubler des sommets (miroir)
    /// avec leurs os et leurs formes.
    pub(crate) fn build_detail(&mut self, maps: &MaterialMaps, extra: ExtraAttributes) {
        let count = self.vertices.len();
        let uv1 = extra
            .uv1
            .filter(|u| u.len() == count)
            .unwrap_or_else(|| vec![[0.0; 2]; count]);
        let colors = extra.colors.filter(|c| c.len() == count);
        let given = extra.tangents.filter(|t| t.len() == count);
        let (tangents, copies) = match (given, maps.normal) {
            (Some(t), _) => (
                t.iter()
                    .map(|&[x, y, z, w]| (Vec3::new(x, y, z), w))
                    .collect(),
                Vec::new(),
            ),
            (None, Some(map)) => {
                let uvs: Vec<[f32; 2]> = self
                    .vertices
                    .iter()
                    .zip(&uv1)
                    .map(|(v, uv1)| {
                        map.place
                            .apply(if map.place.set == 1 { *uv1 } else { v.uv })
                    })
                    .collect();
                compute_tangents(&self.vertices, &uvs, &mut self.indices)
            }
            (None, None) => (
                self.vertices
                    .iter()
                    .map(|v| (any_tangent(Vec3::from(v.normal)), 1.0))
                    .collect(),
                Vec::new(),
            ),
        };
        let source = |i: usize| {
            i.checked_sub(count)
                .and_then(|k| copies.get(k))
                .map_or(i, |&s| s as usize)
        };
        self.detail = tangents
            .iter()
            .enumerate()
            .map(|(i, &(t, sign))| {
                let s = source(i);
                let color = colors.as_ref().map_or([1.0; 4], |c| c[s]);
                DetailVertex::new(t, sign, color, uv1[s])
            })
            .collect();
        fn repeat<T: Copy>(list: &mut Vec<T>, copies: &[u32]) {
            for &s in copies {
                if let Some(&v) = list.get(s as usize) {
                    list.push(v);
                }
            }
        }
        repeat(&mut self.vertices, &copies);
        repeat(&mut self.skin, &copies);
        for t in &mut self.morph_targets {
            repeat(&mut t.positions, &copies);
            repeat(&mut t.normals, &copies);
        }
        if maps.nature == Nature::Skin {
            for (d, bend) in self
                .detail
                .iter_mut()
                .zip(bends(&self.vertices, &self.indices))
            {
                let kept = ((0.5 + bend / BEND_RANGE).clamp(0.0, 1.0) * 255.0).round() as u8;
                let [r, g, b, _] = d.color.to_le_bytes();
                d.color = u32::from_le_bytes([r, g, b, kept]);
            }
        }
    }

    /// Vrai si la surface ne renferme pas de volume : une vitre en simple feuille, par exemple.
    ///
    /// Sur une surface fermée, la somme des aires orientées est nulle, et celle des `x ⊗ aire` vaut
    /// le volume fois l'identité (théorème de la divergence). La seconde reconnaît aussi deux
    /// feuilles qui se font face, comme les vitres gauche et droite d'une voiture.
    pub(crate) fn is_open(&self) -> bool {
        let Some(origin) = self.vertices.first().map(|v| Vec3::from(v.position)) else {
            return false;
        };
        let (mut area, mut sum) = (0.0_f64, DVec3::ZERO);
        let mut moment = DMat3::ZERO;
        let mut size = 0.0_f64;
        for t in self.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = t.map(|i| self.vertices.get(i as usize)) else {
                continue;
            };
            let [p, q, r] = [a, b, c].map(|v| (Vec3::from(v.position) - origin).as_dvec3());
            let side = (q - p).cross(r - p) * 0.5;
            let middle = (p + q + r) / 3.0;
            area += side.length();
            sum += side;
            moment += DMat3::from_cols(middle * side.x, middle * side.y, middle * side.z);
            size = size.max(middle.length());
        }
        let volume = (moment.x_axis.x + moment.y_axis.y + moment.z_axis.z) / 3.0;
        let rest = moment - DMat3::from_diagonal(DVec3::splat(volume));
        let rest = rest
            .to_cols_array()
            .iter()
            .map(|v| v * v)
            .sum::<f64>()
            .sqrt();
        sum.length() > OPEN_SHARE * area || rest > OPEN_SHARE * area * size
    }

    /// Phase 212 : comment la surface dévierait la lumière si elle était de verre ou de métal poli ;
    /// `None` : pas du tout, ou trop peu pour que cela se voie (vitre plate, pare-brise).
    pub(crate) fn bend(&self) -> Option<Bend> {
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for v in &self.vertices {
            let p = Vec3::from(v.position);
            (lo, hi) = (lo.min(p), hi.max(p));
        }
        let center = (lo + hi) * 0.5;
        let (mut area, mut curved, mut volume) = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut radius = 0.0_f32;
        // Direction la plus fréquente des faces, à l'orientation près.
        let mut faces: Vec<(Vec3, f32)> = Vec::new();
        let mut squares = Vec3::ZERO;
        for t in self.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = t.map(|i| self.vertices.get(i as usize)) else {
                continue;
            };
            let [p, q, r] = [a, b, c].map(|v| Vec3::from(v.position) - center);
            let side = (q - p).cross(r - p) * 0.5;
            let own = side.length();
            area += own;
            squares += side * side / own.max(1e-20);
            volume += p.dot(side) / 3.0;
            radius = radius.max(p.length()).max(q.length()).max(r.length());
            let [k, l, m] = [a, b, c].map(|v| Vec3::from(v.normal).normalize_or_zero());
            if k.dot(l).min(l.dot(m)).min(m.dot(k)) < 0.9998 {
                curved += own;
            } else if faces.len() < MOST_FACES {
                let n = side.normalize_or_zero();
                match faces.iter_mut().find(|(f, _)| f.dot(n).abs() > 0.9998) {
                    Some((_, sum)) => *sum += own,
                    None => faces.push((n, own)),
                }
            }
        }
        faces.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        let mut large = [(Vec3::X, 0.0); LARGE_FACES];
        let mut rest = (area, squares);
        for (to, (n, own)) in large.iter_mut().zip(faces) {
            *to = (n, own);
            rest = (rest.0 - own, rest.1 - n * n * own);
        }
        let bend = Bend {
            curved: curved > CURVED_SHARE * area,
            center,
            radius,
            half: (hi - lo) * 0.5,
            volume: volume.abs(),
            faces: large,
            rest: (rest.0.max(0.0), rest.1.max(Vec3::ZERO)),
        };
        bend.stretched(Vec3::ONE).map(|_| bend)
    }

    /// Lot 33 : sens des faces d'une vitre plate, pour son reflet en biais ; `None` : surface courbe,
    /// ou faces de plusieurs sens.
    pub(crate) fn flat_glass(&self) -> Option<FlatGlass> {
        let half = self
            .vertices
            .first()
            .map(|v| Vec3::from(v.position).abs().max_element())?;
        let (mut area, mut cube) = (0.0_f32, half > 0.0);
        let mut largest = (0.0_f32, Vec3::ZERO);
        let sides = || {
            self.indices.as_chunks::<3>().0.iter().filter_map(|t| {
                let [a, b, c] = t.map(|i| self.vertices.get(i as usize));
                let [p, q, r] = [a?, b?, c?].map(|v| Vec3::from(v.position));
                Some(([p, q, r], (q - p).cross(r - p)))
            })
        };
        for (corners, side) in sides() {
            let own = side.length();
            area += own;
            if own > largest.0 {
                largest = (own, side / own);
            }
            // Un cube centré : la plus grande coordonnée d'un point donne sa face.
            cube &= corners.iter().all(|p| {
                let gap = (p.abs() - Vec3::splat(half)).abs();
                gap.max_element() < 1e-4 * half
            }) && side.abs().max_element() > 0.9999 * own;
        }
        if cube && area > 0.0 {
            return Some(FlatGlass::Cube);
        }
        let axis = largest.1;
        let same: f32 = sides()
            .map(|(_, side)| (side.length(), side))
            .filter(|(own, side)| side.dot(axis).abs() > 0.9998 * own)
            .map(|(own, _)| own)
            .sum();
        (area > 0.0 && same > FLAT_SHARE * area).then_some(FlatGlass::Sheet(axis))
    }

    /// Couleur moyenne des sommets (linéaire), sans l'alpha ; blanc si le maillage n'en a pas.
    pub(crate) fn mean_color(&self) -> [f32; 4] {
        let mut sum = [0.0_f32; 3];
        for d in &self.detail {
            for (s, c) in sum.iter_mut().zip(d.color()) {
                *s += c;
            }
        }
        let n = self.detail.len() as f32;
        if n < 1.0 {
            return [1.0; 4];
        }
        [sum[0] / n, sum[1] / n, sum[2] / n, 1.0]
    }

    /// Suit une transformation du maillage (voir [`MeshData::transform`]).
    pub(crate) fn transform_detail(&mut self, matrix: Mat4) {
        let linear = Mat3::from_mat4(matrix);
        let mirror = if linear.determinant() < 0.0 {
            -1.0
        } else {
            1.0
        };
        for d in &mut self.detail {
            let (t, sign) = d.tangent();
            d.tangent = pack_tangent((linear * t).normalize_or(Vec3::X), sign * mirror);
        }
    }
}

/// Matière résumée en une couleur, pour tout ce qui ne lit pas les images : reflets par
/// rayons, décor lointain fusionné, foules, sondes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AverageMaterial {
    /// Moyenne de la texture de couleur seule (linéaire).
    pub texture: [f32; 3],
    /// Métal.
    pub metallic: f32,
    /// Rugosité.
    pub roughness: f32,
    /// Émission.
    pub emissive: [f32; 3],
}

fn srgb(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Moyenne des trois canaux d'une image ; `color` : image sRGB, moyenne en lumière.
fn mean(image: &ImageData, color: bool) -> [f32; 3] {
    let pixels = image.rgba().as_chunks::<4>().0;
    // 4096 pixels répartis suffisent pour une moyenne.
    let step = (pixels.len() / 4096).max(1);
    let mut sum = [0.0_f32; 3];
    let mut n = 0.0_f32;
    for p in pixels.iter().step_by(step) {
        for (s, c) in sum.iter_mut().zip(p) {
            let c = f32::from(*c) / 255.0;
            *s += if color { srgb(c) } else { c };
        }
        n += 1.0;
    }
    sum.map(|s| s / n.max(1.0))
}

impl ModelData {
    /// Part de la surface que couvre la matière `index` d'après l'alpha de sa texture.
    pub(crate) fn alpha_cover(&self, index: usize) -> f32 {
        let Some(m) = self.materials.get(index) else {
            return 1.0;
        };
        let image = m.base_color_texture.and_then(|i| self.images.get(i));
        let (Some(image), AlphaMode::Cut(_) | AlphaMode::Blend) = (image, m.maps.alpha) else {
            return 1.0;
        };
        let pixels = image.rgba().as_chunks::<4>().0;
        let step = (pixels.len() / 4096).max(1);
        let (mut sum, mut n) = (0.0_f32, 0.0_f32);
        for p in pixels.iter().step_by(step) {
            let a = f32::from(p[3]) / 255.0;
            sum += match m.maps.alpha {
                AlphaMode::Cut(at) => f32::from(u8::from(a * m.base_color[3] >= at)),
                _ => a,
            };
            n += 1.0;
        }
        sum / n.max(1.0)
    }

    /// Faux si la texture de couleur de la matière `index` a un pixel qui n'est pas opaque.
    pub(crate) fn has_opaque_texture(&self, index: usize) -> bool {
        let image = (self.materials.get(index))
            .and_then(|m| m.base_color_texture)
            .and_then(|i| self.images.get(i));
        image.is_none_or(|i| i.rgba().as_chunks::<4>().0.iter().all(|p| p[3] == 255))
    }

    /// Matière `index` résumée (voir [`AverageMaterial`]).
    #[must_use]
    pub fn average_material(&self, index: usize) -> AverageMaterial {
        let default = super::model::MaterialData::default();
        let m = self.materials.get(index).unwrap_or(&default);
        let image = |i: Option<usize>| i.and_then(|i| self.images.get(i));
        let surface = image(
            m.maps
                .surface
                .filter(|_| m.maps.has_roughness)
                .map(|s| s.image),
        )
        .map_or([1.0; 3], |i| mean(i, false));
        let glow = image(m.maps.emissive.map(|e| e.image)).map_or([1.0; 3], |i| mean(i, true));
        AverageMaterial {
            texture: image(m.base_color_texture).map_or([1.0; 3], |i| mean(i, true)),
            metallic: m.metallic * surface[2],
            roughness: m.roughness * surface[1],
            emissive: std::array::from_fn(|k| m.emissive[k] * glow[k]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::model::SkinVertex;

    fn vertex(x: f32, y: f32, u: f32, v: f32) -> Vertex3d {
        Vertex3d {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [u, v],
        }
    }

    #[test]
    fn a_sheet_is_open_and_a_block_is_closed() {
        let mesh = |m: &ModelData| m.meshes[0].clone();
        let cube = mesh(&ModelData::cube(2.0, [1.0; 4]));
        assert!(!cube.is_open());
        assert!(!mesh(&ModelData::sphere(0.3, [1.0; 4])).is_open());
        // Vitre épaisse de 4 mm, loin de l'origine de son maillage.
        let mut pane = cube.clone();
        for v in &mut pane.vertices {
            v.position = [v.position[0], v.position[1], 40.0 + v.position[2] * 0.002];
        }
        assert!(!pane.is_open());
        assert!(mesh(&ModelData::plane(1.0, [1.0; 4])).is_open());
        // Deux feuilles face à face : les aires s'annulent, pas le moment.
        let mut pair = cube;
        let keep: Vec<u32> = pair
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| {
                t.iter()
                    .all(|&i| pair.vertices[i as usize].normal[0].abs() > 0.5)
            })
            .flatten()
            .copied()
            .collect();
        assert_eq!(keep.len(), 12);
        pair.indices = keep;
        assert!(pair.is_open());
    }

    #[test]
    fn only_shapes_that_bend_light_are_kept() {
        let mesh = |m: &ModelData| m.meshes[0].clone();
        let ball = mesh(&ModelData::sphere(0.3, [1.0; 4])).bend().unwrap();
        assert!(ball.curved && (ball.radius - 0.15).abs() < 0.01);
        let cube = mesh(&ModelData::cube(2.0, [1.0; 4]));
        assert!(!cube.bend().unwrap().curved);
        // Le même cube aplati par son objet est une vitre ; à peine aplati, encore un bloc.
        let bend = cube.bend().unwrap();
        assert_eq!(bend.stretched(Vec3::new(1.2, 1.4, 0.006)), None);
        assert_eq!(bend.stretched(Vec3::new(0.006, -1.2, 1.4)), None);
        let [u, v, thin] = bend.plate(Vec3::new(1.2, 1.4, 0.006)).unwrap();
        assert_eq!((u, v, thin), (Vec3::X, Vec3::Y, Vec3::Z));
        assert_eq!(bend.plate(Vec3::new(1.0, 1.0, 0.5)), None);
        let (radius, share) = bend.stretched(Vec3::new(1.0, 1.0, 0.5)).unwrap();
        assert!((radius - 1.5).abs() < 1e-4 && (share - 0.5).abs() < 1e-4);
        let ball = mesh(&ModelData::sphere(0.3, [1.0; 4])).bend().unwrap();
        assert!((ball.stretched(Vec3::splat(2.0)).unwrap().0 - 2.0 * ball.radius).abs() < 1e-5);
        assert_eq!(ball.stretched(Vec3::new(1.0, 1.0, 0.004)), None);
        let mut pane = cube;
        for v in &mut pane.vertices {
            v.position[2] *= 0.002;
        }
        assert_eq!(pane.bend(), None);
        assert_eq!(mesh(&ModelData::plane(1.0, [1.0; 4])).bend(), None);
    }

    #[test]
    fn flat_glass_knows_which_way_it_faces() {
        let mesh = |m: &ModelData| m.meshes[0].clone();
        let cube = mesh(&ModelData::cube(1.0, [1.0; 4]));
        assert_eq!(cube.flat_glass(), Some(FlatGlass::Cube));
        assert_eq!(mesh(&ModelData::sphere(1.0, [1.0; 4])).flat_glass(), None);
        // Une vitre de modèle, épaisse de 5 mm par mètre et tournée.
        let turn = Mat3::from_rotation_y(0.7) * Mat3::from_rotation_x(-0.4);
        let mut pane = cube.clone();
        for v in &mut pane.vertices {
            let p = Vec3::from(v.position) * Vec3::new(1.0, 1.0, 0.005);
            v.position = (turn * p).into();
        }
        let Some(FlatGlass::Sheet(axis)) = pane.flat_glass() else {
            panic!("vitre non reconnue");
        };
        assert!(axis.dot(turn * Vec3::Z).abs() > 0.9999);
        // Un pavé n'a pas de sens dominant.
        let mut block = cube;
        for v in &mut block.vertices {
            v.position[2] *= 0.5;
        }
        assert_eq!(block.flat_glass(), None);
        // Relecture des 20 bits comme dans `unpack_flat`, et bits des photons libres.
        for n in [axis, -axis, Vec3::NEG_Z, Vec3::Y] {
            let flags = FlatGlass::Sheet(n).flags(1.52);
            assert_eq!(flags & 15, 4);
            assert_eq!((flags >> 4) & 255, 67);
            let part = |k: u32| ((flags >> k) & 1023) as f32 / 511.0 - 1.0;
            let (x, y) = (part(12), part(22));
            let z = 1.0 - x.abs() - y.abs();
            let back = (-z).max(0.0);
            let read = Vec3::new(x - back.copysign(x), y - back.copysign(y), z).normalize();
            assert!(read.dot(n) > 0.99999, "{n} relu {read}");
        }
        assert_eq!(FlatGlass::Cube.flags(1.5), 8 | 64 << 4);
    }

    fn relief() -> MaterialMaps {
        MaterialMaps {
            normal: Some(TextureMap {
                image: 0,
                place: UvPlace::default(),
            }),
            ..MaterialMaps::default()
        }
    }

    #[test]
    fn packed_vertex_data_comes_back() {
        for (t, sign) in [
            (Vec3::X, 1.0),
            (Vec3::new(-0.3, 0.5, -0.8).normalize(), -1.0),
            (Vec3::NEG_Z, 1.0),
        ] {
            let d = DetailVertex::new(t, sign, [0.25, 1.0, 0.0, 0.5], [0.1, 0.2]);
            let (back, side) = d.tangent();
            assert!(back.distance(t) < 1e-3, "{t} → {back}");
            assert_eq!(side, sign);
            let color = d.color();
            assert!((color[0] - 0.25).abs() < 0.005 && (color[3] - 0.5).abs() < 0.005);
        }
    }

    /// Deux moitiés qui partagent l'arête du milieu, avec l'image retournée d'un côté : la
    /// tangente suit l'image de chaque côté, et les sommets communs sont dédoublés avec leurs os.
    #[test]
    fn a_mirrored_seam_gets_its_own_vertices() {
        let mut mesh = MeshData {
            name: String::new(),
            vertices: vec![
                vertex(-1.0, 0.0, 1.0, 1.0),
                vertex(0.0, 0.0, 0.0, 1.0),
                vertex(1.0, 0.0, 1.0, 1.0),
                vertex(-1.0, 1.0, 1.0, 0.0),
                vertex(0.0, 1.0, 0.0, 0.0),
                vertex(1.0, 1.0, 1.0, 0.0),
            ],
            indices: vec![0, 1, 4, 0, 4, 3, 1, 2, 5, 1, 5, 4],
            material: 0,
            skin: (0..6)
                .map(|i| SkinVertex {
                    joints: [i, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                })
                .collect(),
            morph_targets: Vec::new(),
            detail: Vec::new(),
        };
        mesh.build_detail(&relief(), ExtraAttributes::default());
        assert_eq!((mesh.vertices.len(), mesh.detail.len()), (8, 8));
        assert_eq!(mesh.skin.len(), 8);
        assert_eq!(mesh.vertices[6].position, [0.0, 0.0, 0.0]);
        assert_eq!(mesh.skin[6].joints[0], 1);
        for (tri, x) in mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip([-1.0, -1.0, 1.0, 1.0])
        {
            for &i in tri {
                let (t, sign) = mesh.detail[i as usize].tangent();
                assert!(
                    t.distance(Vec3::new(x, 0.0, 0.0)) < 1e-3,
                    "sommet {i} : {t}"
                );
                // Le vert de l'image monte toujours vers le haut du maillage.
                assert!((Vec3::Z.cross(t) * sign).distance(Vec3::Y) < 1e-3);
            }
        }
    }
}
