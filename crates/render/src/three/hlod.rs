//! Phase 92 — Tamis 2 : HLOD. Les objets immobiles d'un carré de terrain éloigné de la
//! caméra sont fusionnés en un seul maillage (leurs niveaux de détail les plus simples),
//! dessiné en un appel au lieu de centaines. Les couleurs de chaque objet sont rangées dans
//! une petite palette (une texture d'un texel par objet) : le shader PBR ordinaire suffit.
//!
//! Un carré n'est fusionné qu'une fois son contenu stable quelques images (signature
//! inchangée). S'il change ensuite, il est **réparé** : les triangles d'un objet parti
//! s'effacent, un objet arrivé se dessine à part jusqu'à la prochaine fusion. Un changement que
//! l'on ne sait pas suivre le rend en objets séparés.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::{DVec3, Mat3, Vec3};

use super::maps::AverageMaterial;
use super::model::{MaterialData, MeshData, ModelData, Vertex3d};
use super::renderer::{BackgroundJob, ModelId, ModelInstance};
use crate::ImageData;

/// Modèle « carré vide » : tout y est trop petit pour être vu à la distance de fusion.
pub(crate) const EMPTY: ModelId = ModelId(u32::MAX);
/// Côté d'un carré de HLOD, en mètres.
pub const HLOD_CELL: f32 = 64.0;
/// Images de contenu inchangé avant la fusion d'un carré.
pub(crate) const STABLE_FRAMES: u32 = 8;
/// Carrés fusionnés en même temps, chacun sur son fil, pendant que le jeu continue.
pub(crate) const MERGES_AT_ONCE: usize = 4;
/// Hors écran, une fusion en cours depuis ce nombre d'images est attendue : deux suites d'images
/// égales donnent le même résultat. Une fenêtre n'attend jamais.
pub(crate) const MERGE_MAX_AGE: u32 = 8;
/// Phase 105 : à partir de ce nombre d'instances, les objets des carrés en attente de fusion
/// restent hors de la structure des rayons (TLAS) jusqu'à leur fusion. Chaque carré fusionné
/// la fait reconstruire en entier : avec 200 000 objets, wgpu y passait ~50 ms par image.
pub(crate) const DEFER_RAYS_ABOVE: usize = 20_000;
/// Largeur de la palette (texels) ; un carré fusionne au plus `PALETTE_WIDTH²` objets.
const PALETTE_WIDTH: u32 = 256;
/// Un modèle plus lourd que ce nombre de triangles (au niveau le plus simple) n'est jamais
/// fusionné : il garderait trop de géométrie.
const MAX_SOURCE_TRIANGLES: usize = 4096;

/// Géométrie qu'un modèle apporte à un HLOD : son niveau de détail le plus simple et sa
/// couleur moyenne (couleur de base × moyenne de la texture, linéaire), chaque matériau
/// comptant selon la surface qu'il couvre.
#[derive(Debug, Clone)]
pub(crate) struct HlodSource {
    meshes: Vec<MeshData>,
    color: [f32; 4],
    /// Couleur moyenne des textures seules (blanc sans texture) : une surcharge de matériau
    /// remplace la couleur de base, pas la texture.
    texture: [f32; 4],
    /// Métal et rugosité moyens.
    surface: (f32, f32),
    /// Boîte du modèle (repère du modèle).
    bounds: (Vec3, Vec3),
}

impl HlodSource {
    /// Source d'un modèle statique, `None` s'il est trop lourd.
    pub(crate) fn new(model: &ModelData, coarsest: Option<&[MeshData]>) -> Option<Self> {
        let meshes = coarsest.unwrap_or(&model.meshes);
        let triangles: usize = meshes.iter().map(|m| m.indices.len() / 3).sum();
        if triangles == 0 || triangles > MAX_SOURCE_TRIANGLES {
            return None;
        }
        let materials: Vec<([f32; 4], [f32; 4], AverageMaterial)> = model
            .materials
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let average = model.average_material(i);
                let [r, g, b] = average.texture;
                (m.base_color, [r, g, b, 1.0], average)
            })
            .collect();
        let (mut color, mut texture, mut surface) = ([0.0; 4], [0.0; 4], (0.0, 0.0));
        let mut total = 0.0_f32;
        for mesh in meshes {
            let Some((base, tex, m)) = materials.get(mesh.material) else {
                continue;
            };
            let area = mesh_area(mesh).max(1e-9);
            let own = mesh.mean_color();
            let tex: [f32; 4] = std::array::from_fn(|k| tex[k] * own[k]);
            for k in 0..4 {
                color[k] += base[k] * tex[k] * area;
                texture[k] += tex[k] * area;
            }
            surface.0 += m.metallic * area;
            surface.1 += m.roughness * area;
            total += area;
        }
        if total > 0.0 {
            color = color.map(|c| c / total);
            texture = texture.map(|c| c / total);
            surface = (surface.0 / total, surface.1 / total);
        } else {
            (color, texture, surface) = ([0.8; 4], [1.0; 4], (0.0, 0.5));
        }
        Some(Self {
            meshes: meshes.to_vec(),
            color,
            texture,
            surface,
            bounds: model.bounds()?,
        })
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn mesh_area(mesh: &MeshData) -> f32 {
    let at = |i: u32| {
        mesh.vertices
            .get(i as usize)
            .map(|v| Vec3::from(v.position))
    };
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|t| {
            let (a, b, c) = (at(t[0])?, at(t[1])?, at(t[2])?);
            Some((b - a).cross(c - a).length() * 0.5)
        })
        .sum()
}

/// Carré du terrain (x, z) contenant `p`.
#[must_use]
pub fn hlod_cell(p: Vec3) -> (i32, i32) {
    (
        (p.x / HLOD_CELL).floor() as i32,
        (p.z / HLOD_CELL).floor() as i32,
    )
}

/// Empreinte d'une instance (modèle, placement, teinte, couleur) : la somme des empreintes
/// d'un carré change dès qu'un de ses objets change.
#[must_use]
pub(crate) fn instance_hash(i: &ModelInstance) -> u64 {
    // Chaque mot est mélangé indépendamment (avec sa position) puis additionné : pas de
    // chaîne de dépendances, le processeur traite les mots en parallèle.
    let t = &i.transform;
    let color = i.material.as_ref().map_or([0.0; 4], |m| m.base_color);
    let words: [f32; 20] = [
        t.x_axis.x, t.x_axis.y, t.x_axis.z, t.y_axis.x, t.y_axis.y, t.y_axis.z, t.z_axis.x,
        t.z_axis.y, t.z_axis.z, t.w_axis.x, t.w_axis.y, t.w_axis.z, i.tint[0], i.tint[1],
        i.tint[2], i.tint[3], color[0], color[1], color[2], color[3],
    ];
    let mut h = u64::from(i.model.0).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for (k, w) in words.iter().enumerate() {
        let x =
            (u64::from(w.to_bits()) | ((k as u64 + 1) << 32)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h = h.wrapping_add(x ^ (x >> 29));
    }
    // Mélange final : une somme d'empreintes proches resterait corrélée.
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 33)
}

/// Sommets d'un objet dans le maillage fusionné : début et nombre.
pub(crate) type Share = [u32; 2];

/// Ce que contient le maillage fusionné d'un carré, pour le réparer sans le refaire.
#[derive(Debug, Clone, Default)]
pub(crate) struct Content {
    /// Objets fusionnés, par place dans la scène : empreinte et sommets ; empreinte `None` : effacé.
    members: Vec<(u32, Option<u64>, Share)>,
    erased: usize,
    /// Objets arrivés depuis, dessinés à part, et leur empreinte.
    extras: BTreeMap<u32, u64>,
    /// Sommets à effacer sur la carte graphique.
    pub wipe: Vec<Share>,
}

impl Content {
    /// `members` : place et empreinte de chaque objet fusionné, dans l'ordre de la scène.
    pub fn new(members: &[(u32, u64)], shares: &[Share]) -> Self {
        let shares = shares.iter().copied().chain(std::iter::repeat([0, 0]));
        let members = members.iter().zip(shares);
        Self {
            members: members
                .map(|((k, h), share)| (*k, Some(*h), share))
                .collect(),
            ..Self::default()
        }
    }

    /// L'objet `k`, d'empreinte `hash`, quitte le carré : ce que le maillage perd d'empreinte.
    /// `None` : il n'y est pas.
    pub fn remove(&mut self, k: u32, hash: u64) -> Option<u64> {
        if self.extras.get(&k) == Some(&hash) {
            self.extras.remove(&k);
            return Some(0);
        }
        let at = self.members.binary_search_by_key(&k, |m| m.0).ok()?;
        let member = &mut self.members[at];
        if member.1 != Some(hash) {
            return None;
        }
        member.1 = None;
        self.erased += 1;
        if member.2[1] > 0 {
            self.wipe.push(member.2);
        }
        Some(hash)
    }

    /// L'objet `k` arrive : il sera dessiné à part.
    pub fn add(&mut self, k: u32, hash: u64) {
        self.extras.insert(k, hash);
    }

    /// Empreinte des objets dessinés à part.
    pub fn extra_hash(&self) -> u64 {
        self.extras.values().fold(0, |sum, h| sum.wrapping_add(*h))
    }

    /// Oublie les objets dessinés à part. Vrai s'il y en avait.
    pub fn forget_extras(&mut self) -> bool {
        !std::mem::take(&mut self.extras).is_empty()
    }

    pub fn extras(&self) -> impl Iterator<Item = u32> {
        self.extras.keys().copied()
    }

    /// Une nouvelle fusion vaut la peine : des objets à part, ou un quart du maillage effacé.
    pub fn worn(&self) -> bool {
        !self.extras.is_empty() || self.erased * 4 > self.members.len()
    }

    /// L'objet `k` est dans le maillage.
    #[cfg(debug_assertions)]
    pub fn holds(&self, k: u32, hash: u64) -> bool {
        (self.members.binary_search_by_key(&k, |m| m.0))
            .is_ok_and(|at| self.members[at].1 == Some(hash))
    }
}

/// État d'un carré d'une image à l'autre.
#[derive(Debug, Clone, Default)]
pub(crate) struct HlodCell {
    /// Signature du contenu à la dernière image.
    pub signature: u64,
    /// Images consécutives avec cette signature.
    pub stable: u32,
    /// Le contenu a déjà changé depuis l'apparition du carré (objets qui bougent).
    pub changed: bool,
    /// Modèle fusionné et la signature des objets qu'il représente encore.
    pub built: Option<(u64, ModelId)>,
    pub content: Content,
    /// Boîte du contenu du carré (monde).
    pub bounds: (Vec3, Vec3),
    /// Distance de la caméra au carré quand il a été fusionné : les objets trop petits à
    /// cette distance ont été laissés de côté. Le carré est refait si la caméra s'en
    /// rapproche nettement (ils redeviendraient visibles) ou s'en éloigne beaucoup.
    pub built_distance: f32,
    /// Phase 113 : l'origine vient de changer. Les mêmes objets n'ont plus la même signature.
    pub moved: bool,
}

impl HlodCell {
    /// Un objet du carré passe de `old` à `new` (empreintes) : répare sa fusion, s'il en a une.
    pub fn repair(&mut self, k: u32, old: Option<u64>, new: Option<u64>) {
        let Some((built, _)) = self.built.as_mut() else {
            return;
        };
        // Un départ inconnu laisse une signature fausse : le carré repasse en objets séparés.
        if let Some(lost) = old.and_then(|hash| self.content.remove(k, hash)) {
            *built = built.wrapping_sub(lost);
        }
        if let Some(hash) = new {
            self.content.add(k, hash);
        }
    }

    /// Le maillage et les objets à part sont tout le contenu du carré.
    #[must_use]
    pub fn whole(&self) -> bool {
        (self.built).is_some_and(|(built, _)| {
            built.wrapping_add(self.content.extra_hash()) == self.signature
        })
    }

    /// La fusion faite à `built_distance` convient-elle encore à `distance` ?
    #[must_use]
    pub fn fits(&self, distance: f32) -> bool {
        distance >= self.built_distance * 0.75 && distance <= self.built_distance * 2.0
    }
}

/// Carrés marqués dans une grille dense : lue une fois par objet, elle coûte bien moins
/// qu'une table de hachage.
#[derive(Debug, Default)]
pub(crate) struct PendingGrid {
    min: (i32, i32),
    size: (usize, usize),
    cells: Vec<bool>,
    count: usize,
}

impl PendingGrid {
    pub fn new(min: (i32, i32), size: (usize, usize)) -> Self {
        Self {
            min,
            size,
            cells: vec![false; size.0 * size.1],
            count: 0,
        }
    }

    fn slot(&self, cell: (i32, i32)) -> Option<usize> {
        let x = usize::try_from(i64::from(cell.0) - i64::from(self.min.0)).ok()?;
        let z = usize::try_from(i64::from(cell.1) - i64::from(self.min.1)).ok()?;
        (x < self.size.0 && z < self.size.1).then_some(x + z * self.size.0)
    }

    pub fn set(&mut self, cell: (i32, i32), value: bool) {
        if let Some(slot) = self.slot(cell)
            && self.cells[slot] != value
        {
            self.cells[slot] = value;
            if value {
                self.count += 1;
            } else {
                self.count -= 1;
            }
        }
    }

    pub fn contains(&self, cell: (i32, i32)) -> bool {
        self.slot(cell).is_some_and(|slot| self.cells[slot])
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// Cache des carrés et des modèles fusionnés (emplacements réutilisés).
#[derive(Debug, Default)]
pub(crate) struct HlodCache {
    pub cells: HashMap<(i32, i32), HlodCell>,
    /// Modèles fusionnés devenus inutiles, à réutiliser.
    pub free: Vec<ModelId>,
    /// Carrés stables qui attendent leur première fusion (dernière image).
    pub pending: PendingGrid,
    /// Fusions en cours sur d'autres fils.
    pub merges: Vec<Merge>,
}

impl HlodCache {
    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`, un nombre entier de carrés.
    pub fn move_origin(&mut self, delta: DVec3) {
        let steps = delta / f64::from(HLOD_CELL);
        let (x, z) = (steps.x.round() as i32, steps.z.round() as i32);
        self.cells = std::mem::take(&mut self.cells)
            .into_iter()
            .map(|((cx, cz), cell)| {
                (
                    (cx - x, cz - z),
                    HlodCell {
                        moved: true,
                        ..cell
                    },
                )
            })
            .collect();
        for cell in self.cells.values_mut() {
            cell.content.forget_extras();
        }
        for merge in &mut self.merges {
            merge.cell = (merge.cell.0 - x, merge.cell.1 - z);
        }
    }

    /// Reprend sous sa nouvelle signature un carré dont seule l'origine a changé.
    pub fn renew(&mut self, key: (i32, i32), signature: u64) {
        let Some(cell) = self.cells.get_mut(&key) else {
            return;
        };
        let before = std::mem::replace(&mut cell.signature, signature);
        if let Some((built, _)) = cell.built.as_mut().filter(|(built, _)| *built == before) {
            *built = signature;
        }
        for merge in &mut self.merges {
            if merge.cell == key && merge.signature == before {
                merge.signature = signature;
            }
        }
    }
}

/// Fusion d'un carré en cours sur un autre fil.
#[derive(Debug)]
pub(crate) struct Merge {
    pub cell: (i32, i32),
    /// Contenu du carré au lancement : s'il a changé entre-temps, le résultat est jeté.
    pub signature: u64,
    /// Distance de la caméra au carré au lancement.
    pub distance: f32,
    /// Images écoulées depuis le lancement.
    pub age: u32,
    /// Un objet du carré a changé depuis : même à contenu égal, leurs places ne sont plus les
    /// mêmes. Le résultat est jeté.
    pub stale: bool,
    /// Modèle fusionné, déjà envoyé au GPU par le fil de fusion ; `None` s'il n'y a rien à voir.
    pub result: BackgroundJob<(Option<(ModelData, MergedParts)>, Content)>,
}

/// Ce que le fil de fusion prépare d'un carré en plus de sa géométrie.
#[derive(Debug)]
pub(crate) struct MergedParts {
    /// Couleur moyenne, pour les rayons.
    pub color: [f32; 4],
    /// Tampons du GPU, un par maillage.
    pub buffers: Vec<(wgpu::Buffer, wgpu::Buffer)>,
    /// Boîte du carré.
    pub bounds: (Vec3, Vec3),
}

/// Tailles qui décident du sort d'un objet dans un carré fusionné, en mètres de diamètre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MergeSizes {
    /// En dessous : l'objet disparaît (il ferait moins d'un pixel ou deux à cette distance).
    pub drop_below: f32,
    /// En dessous : l'objet devient sa boîte (12 triangles).
    pub box_below: f32,
}

/// Les 6 faces d'une boîte (normale, 4 coins en indices de `corners`).
const BOX_FACES: [(Vec3, [usize; 4]); 6] = [
    (Vec3::X, [1, 3, 7, 5]),
    (Vec3::NEG_X, [0, 4, 6, 2]),
    (Vec3::Y, [2, 6, 7, 3]),
    (Vec3::NEG_Y, [0, 1, 5, 4]),
    (Vec3::Z, [4, 5, 7, 6]),
    (Vec3::NEG_Z, [0, 2, 3, 1]),
];

/// Fusionne `members` (repère monde) en un modèle placé à `origin` : géométrie des niveaux
/// les plus simples (ou une boîte pour les petits objets), normales tournées, une couleur
/// de palette par objet. Renvoie aussi les sommets de chaque objet.
pub(crate) fn merge_cell(
    members: &[ModelInstance],
    source: impl Fn(ModelId) -> Option<Arc<HlodSource>>,
    origin: Vec3,
    sizes: MergeSizes,
) -> (Option<ModelData>, Vec<Share>) {
    let mut shares = vec![[0, 0]; members.len()];
    let mut sources: HashMap<u32, Option<Arc<HlodSource>>> = HashMap::new();
    let mut vertices: Vec<Vertex3d> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let count = members.len().min((PALETTE_WIDTH * PALETTE_WIDTH) as usize) as u32;
    let rows = count.div_ceil(PALETTE_WIDTH).max(1);
    let mut palette = vec![0_u8; (PALETTE_WIDTH * rows * 4) as usize];
    // Métal et rugosité moyens des objets (un seul matériau pour le carré).
    let (mut metallic, mut roughness, mut kept) = (0.0_f32, 0.0_f32, 0.0_f32);
    for (k, instance) in members.iter().take(count as usize).enumerate() {
        let entry = sources
            .entry(instance.model.0)
            .or_insert_with(|| source(instance.model));
        let Some(src) = entry.as_ref() else {
            continue;
        };
        let k = k as u32;
        let uv = [
            ((k % PALETTE_WIDTH) as f32 + 0.5) / PALETTE_WIDTH as f32,
            ((k / PALETTE_WIDTH) as f32 + 0.5) / rows as f32,
        ];
        let normal_matrix = Mat3::from_mat4(instance.transform).inverse().transpose();
        // Même calcul que le shader : couleur de base (surcharge prioritaire) × texture ×
        // teinte.
        let base = instance.material.as_ref().map_or(src.color, |m| {
            std::array::from_fn(|c| m.base_color[c] * src.texture[c])
        });
        let px = (k * 4) as usize;
        for c in 0..3 {
            let v = linear_to_srgb(base[c] * instance.tint[c]);
            palette[px + c] = (v * 255.0).round() as u8;
        }
        palette[px + 3] = 255;
        let scale = instance
            .transform
            .x_axis
            .truncate()
            .length()
            .max(instance.transform.y_axis.truncate().length())
            .max(instance.transform.z_axis.truncate().length());
        let size = (src.bounds.1 - src.bounds.0).length() * scale;
        if size < sizes.drop_below {
            continue;
        }
        let (m, r) = instance
            .material
            .as_ref()
            .map_or(src.surface, |o| (o.metallic, o.roughness));
        metallic += m;
        roughness += r;
        kept += 1.0;
        let first = vertices.len() as u32;
        if size < sizes.box_below {
            let (lo, hi) = src.bounds;
            let corners: [Vec3; 8] = std::array::from_fn(|c| {
                let local = Vec3::new(
                    if c & 1 == 0 { lo.x } else { hi.x },
                    if c & 2 == 0 { lo.y } else { hi.y },
                    if c & 4 == 0 { lo.z } else { hi.z },
                );
                instance.transform.transform_point3(local) - origin
            });
            for (normal, quad) in BOX_FACES {
                let start = vertices.len() as u32;
                let n = (normal_matrix * normal).normalize_or(Vec3::Y);
                vertices.extend(quad.map(|c| Vertex3d {
                    position: corners[c].to_array(),
                    normal: n.to_array(),
                    uv,
                }));
                if instance.transform.determinant() < 0.0 {
                    indices.extend([start, start + 2, start + 1, start, start + 3, start + 2]);
                } else {
                    indices.extend([start, start + 1, start + 2, start, start + 2, start + 3]);
                }
            }
            shares[k as usize] = [first, vertices.len() as u32 - first];
            continue;
        }
        for mesh in &src.meshes {
            let start = vertices.len() as u32;
            vertices.extend(mesh.vertices.iter().map(|v| {
                let p = instance.transform.transform_point3(Vec3::from(v.position)) - origin;
                let n = (normal_matrix * Vec3::from(v.normal)).normalize_or(Vec3::Y);
                Vertex3d {
                    position: p.to_array(),
                    normal: n.to_array(),
                    uv,
                }
            }));
            // Miroir (échelle négative) : on retourne l'ordre des triangles.
            let flip = instance.transform.determinant() < 0.0;
            for t in mesh.indices.as_chunks::<3>().0 {
                if flip {
                    indices.extend([start + t[0], start + t[2], start + t[1]]);
                } else {
                    indices.extend([start + t[0], start + t[1], start + t[2]]);
                }
            }
        }
        shares[k as usize] = [first, vertices.len() as u32 - first];
    }
    if indices.is_empty() {
        return (None, shares);
    }
    let Ok(image) = ImageData::from_rgba(PALETTE_WIDTH, rows, palette) else {
        return (None, shares);
    };
    let merged = ModelData {
        notes: Vec::new(),
        lods: Vec::new(),
        origin: format!("HLOD ({} objets)", members.len()),
        meshes: vec![MeshData {
            name: "hlod".to_owned(),
            vertices,
            indices,
            material: 0,
            skin: Vec::new(),
            morph_targets: Vec::new(),
            detail: Vec::new(),
        }],
        materials: vec![MaterialData {
            name: "palette".to_owned(),
            base_color: [1.0; 4],
            base_color_texture: Some(0),
            metallic: metallic / kept.max(1.0),
            roughness: roughness / kept.max(1.0),
            ..MaterialData::default()
        }],
        images: vec![image],
        skeleton: super::animation::Skeleton::default(),
    };
    (Some(merged), shares)
}

/// Couleur moyenne (linéaire) d'un modèle fusionné, pondérée par la surface des triangles :
/// un rayon qui touche un carré HLOD ne lit qu'une couleur par instance (phase 104).
pub(crate) fn mean_color(model: &ModelData) -> [f32; 4] {
    let (Some(mesh), Some(palette)) = (model.meshes.first(), model.images.first()) else {
        return [0.8; 4];
    };
    let (width, height) = (palette.width(), palette.height());
    let rgba = palette.rgba();
    let (mut sum, mut total) = (Vec3::ZERO, 0.0_f32);
    for t in mesh.indices.as_chunks::<3>().0 {
        let [Some(a), Some(b), Some(c)] = t.map(|i| mesh.vertices.get(i as usize)) else {
            continue;
        };
        let origin = Vec3::from(a.position);
        let area = (Vec3::from(b.position) - origin)
            .cross(Vec3::from(c.position) - origin)
            .length();
        let x = ((a.uv[0] * width as f32) as u32).min(width.saturating_sub(1));
        let y = ((a.uv[1] * height as f32) as u32).min(height.saturating_sub(1));
        let px = ((y * width + x) * 4) as usize;
        let Some(texel) = rgba.get(px..px + 3) else {
            continue;
        };
        let color = Vec3::from_array(std::array::from_fn(|k| {
            srgb_to_linear(f32::from(texel[k]) / 255.0)
        }));
        sum += color * area;
        total += area;
    }
    if total <= 0.0 {
        return [0.8; 4];
    }
    (sum / total).extend(1.0).to_array()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    #[test]
    fn pending_grid_marks_cells() {
        let mut grid = PendingGrid::new((-2, 3), (4, 2));
        assert!(grid.is_empty() && !grid.contains((-2, 3)));
        grid.set((1, 4), true);
        grid.set((1, 4), true);
        assert!(grid.contains((1, 4)) && !grid.contains((0, 4)) && !grid.is_empty());
        // Hors de la grille : ignoré.
        grid.set((2, 4), true);
        assert!(!grid.contains((2, 4)) && !grid.contains((-3, 4)) && !grid.contains((1, 5)));
        grid.set((1, 4), false);
        assert!(grid.is_empty());
    }

    #[test]
    fn cells_and_hashes() {
        assert_eq!(hlod_cell(Vec3::new(10.0, 5.0, -1.0)), (0, -1));
        assert_eq!(hlod_cell(Vec3::new(64.0, 0.0, 130.0)), (1, 2));
        let a = ModelInstance::new(ModelId(0), Mat4::from_translation(Vec3::X));
        let mut b = a;
        assert_eq!(instance_hash(&a), instance_hash(&b));
        b.tint[0] = 0.5;
        assert_ne!(instance_hash(&a), instance_hash(&b));
    }

    #[test]
    fn override_keeps_the_texture_color() {
        // Damier noir et blanc : moyenne linéaire 0,5. Surcharge rouge : rouge sombre, comme
        // à l'écran, et non rouge vif.
        let mut cube = ModelData::cube(1.0, [1.0; 4]);
        let rgba = vec![255, 255, 255, 255, 0, 0, 0, 255];
        cube.images = vec![ImageData::from_rgba(2, 1, rgba).expect("image")];
        cube.materials[0].base_color_texture = Some(0);
        let source = HlodSource::new(&cube, None).map(Arc::new);
        let mut i = ModelInstance::new(ModelId(0), Mat4::IDENTITY);
        i.material = Some(super::super::MaterialOverride {
            base_color: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        });
        let sizes = MergeSizes {
            drop_below: 0.0,
            box_below: 0.0,
        };
        let merged = merge_cell(&[i], |_| source.clone(), Vec3::ZERO, sizes)
            .0
            .expect("fusion");
        assert_eq!(merged.images[0].rgba()[0], 188);
        assert_eq!(&merged.images[0].rgba()[1..3], &[0, 0]);
    }

    #[test]
    fn merge_places_and_colors_every_member() {
        let cube = ModelData::cube(1.0, [1.0, 0.0, 0.0, 1.0]);
        let source = HlodSource::new(&cube, None).map(Arc::new);
        assert!(source.is_some());
        let a = ModelInstance::new(
            ModelId(0),
            Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)),
        );
        let mut b = ModelInstance::new(
            ModelId(0),
            Mat4::from_scale_rotation_translation(
                Vec3::splat(2.0),
                glam::Quat::IDENTITY,
                Vec3::new(20.0, 0.0, 0.0),
            ),
        );
        b.tint = [0.0, 1.0, 0.0, 1.0];
        let sizes = MergeSizes {
            drop_below: 0.0,
            box_below: 0.0,
        };
        let (merged, shares) = merge_cell(
            &[a, b],
            |_| source.clone(),
            Vec3::new(10.0, 0.0, 0.0),
            sizes,
        );
        let Some(merged) = merged else {
            panic!("fusion vide");
        };
        let each = cube.meshes[0].vertices.len() as u32;
        assert_eq!(shares, [[0, each], [each, each]]);
        assert_eq!(merged.triangle_count(), cube.triangle_count() * 2);
        let Some((lo, hi)) = merged.bounds() else {
            panic!("pas de bornes");
        };
        // a : [-0.5, 0.5] autour de 0 (origine 10) ; b : [9, 11] (×2 autour de 10).
        assert!(
            (lo.x + 0.5).abs() < 1e-4 && (hi.x - 11.0).abs() < 1e-4,
            "{lo} {hi}"
        );
        let rgba = merged.images[0].rgba();
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[0, 0, 0, 255]);
        // Couleur vue par les rayons : a rouge (surface 1), b noir (surface 4).
        let mean = mean_color(&merged);
        assert!((mean[0] - 0.2).abs() < 1e-3 && mean[1] < 1e-3, "{mean:?}");
        // Petits objets : a (diamètre 1,7 m) disparaît, b (3,5 m) devient une boîte.
        let sizes = MergeSizes {
            drop_below: 2.0,
            box_below: 4.0,
        };
        let (Some(small), shares) = merge_cell(&[a, b], |_| source.clone(), Vec3::ZERO, sizes)
        else {
            panic!("fusion vide");
        };
        assert_eq!(shares, [[0, 0], [0, 24]]);
        assert_eq!(small.triangle_count(), 12);
        let Some((lo, hi)) = small.bounds() else {
            panic!("pas de bornes");
        };
        assert!(
            (lo.x - 19.0).abs() < 1e-4 && (hi.x - 21.0).abs() < 1e-4,
            "{lo} {hi}"
        );
    }

    #[test]
    fn a_repaired_cell_still_holds_all_its_objects() {
        let content = Content::new(&[(3, 10), (5, 20), (9, 30)], &[[0, 24], [24, 24], [48, 0]]);
        let mut cell = HlodCell {
            signature: 60,
            built: Some((60, ModelId(7))),
            content,
            ..HlodCell::default()
        };
        assert!(cell.whole() && !cell.content.worn());
        // 5 s'en va : ses sommets sont à effacer.
        cell.signature = 40;
        assert!(!cell.whole());
        cell.repair(5, Some(20), None);
        assert!(cell.whole());
        assert_eq!(cell.content.wipe, [[24, 24]]);
        // 12 arrive puis change, et 9, trop petit pour être dans le maillage, s'en va.
        cell.signature = 10 + 44;
        cell.repair(12, None, Some(40));
        cell.repair(12, Some(40), Some(44));
        cell.repair(9, Some(30), None);
        assert!(cell.whole() && cell.content.worn());
        assert_eq!(cell.content.extras().collect::<Vec<_>>(), [12]);
        assert_eq!(cell.content.wipe.len(), 1);
        // Un départ inconnu : le carré ne sait plus ce qu'il contient.
        cell.signature -= 10;
        cell.repair(4, Some(10), None);
        assert!(!cell.whole());
    }
}
