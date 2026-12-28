//! Phase 70 (Lueur) : champ de distance d'un modèle, calculé une fois au chargement (CPU).
//!
//! Le modèle est voxelisé dans sa boîte (au plus [`FIELD_MAX_RES`] voxels sur le plus grand
//! axe), puis une transformée de distance euclidienne exacte (Felzenszwalb, 3 passes)
//! donne, pour chaque voxel, la distance à la surface la plus proche. La couleur de surface
//! (couleur de base × texture lue aux coordonnées UV) est gardée dans les voxels proches de
//! la surface. Le champ est **non signé** (coque) : il sert à lancer des rayons, pas à
//! savoir ce qui est « dedans ».
//!
//! Au rendu, les champs des instances sont assemblés sur le GPU dans les volumes de
//! la scène autour de la caméra (voir `lueur.wgsl`, passe `splat`).

use glam::{Vec2, Vec3};

use super::super::maps::UvPlace;
use super::super::model::ModelData;

/// Voxels sur le plus grand axe du champ d'un modèle (bordure non comprise).
pub const FIELD_MAX_RES: u32 = 32;
/// Au-delà de cette taille de voxel (unités du modèle), un grand modèle a droit à plus de voxels :
/// découpé en 32, un village de 80 m avait des murs épais de 2,6 m et un terrain de 500 m
/// enterrait tout ce qu'il porte sous 8 m de matière, donc dans le noir.
const COARSE_VOXEL: f32 = 0.5;
/// Voxels d'un grand modèle (4 Mo).
const LARGE_FIELD: f32 = 1024.0 * 1024.0;
/// Voxels vides ajoutés de chaque côté de la boîte du modèle.
const PAD: u32 = 1;
/// Distance codée sur 8 bits : quarts de voxel (au plus 47,75 voxels).
const DIST_STEPS_PER_VOXEL: f32 = 4.0;
/// À partir de cette valeur de l'octet, la distance est **signée** (positive du côté que regarde
/// la surface) et vaut `(octet - SIGNED_ZERO) / SIGNED_STEPS` voxels. Même code que `field_dist`
/// (lueur.wgsl).
const SIGNED_FROM: u32 = 192;
const SIGNED_ZERO: f32 = 224.0;
const SIGNED_STEPS: f32 = 16.0;

/// Champ de distance d'un modèle (repère du modèle).
#[derive(Debug, Clone, PartialEq)]
pub struct MeshField {
    /// Coin minimal du voxel (0, 0, 0), repère du modèle.
    pub origin: Vec3,
    /// Côté d'un voxel, en unités du modèle.
    pub voxel: f32,
    /// Voxels sur chaque axe.
    pub dims: [u32; 3],
    /// Un `u32` par voxel (x d'abord, puis y, puis z) : octets R, G, B (couleur de surface
    /// linéaire) et distance en quarts de voxel dans l'octet de poids fort.
    pub data: Vec<u32>,
    /// Lumière émise par la surface la plus proche, un mot rgb9e5 par voxel ; vide si le modèle
    /// n'éclaire pas (phase 121).
    pub emission: Vec<u32>,
    /// Voxels touchés par la surface.
    pub surface_voxels: u32,
}

impl MeshField {
    /// Calcule le champ d'un modèle. `None` pour un modèle animé par squelette (il bouge :
    /// sa forme de repos ne dit rien de l'image) ou sans triangle.
    #[must_use]
    pub fn from_model(model: &ModelData) -> Option<Self> {
        if model.is_skinned() {
            return None;
        }
        let (min, max) = model.bounds()?;
        let mut voxels = Voxels::new(min, max);
        for mesh in &model.meshes {
            let material = model.materials.get(mesh.material);
            let base = material.map_or([0.8, 0.8, 0.8, 1.0], |m| m.base_color);
            let emissive = material.map_or([0.0; 3], |m| m.emissive);
            let texture = material
                .and_then(|m| m.base_color_texture)
                .and_then(|t| model.images.get(t));
            let maps = material.map(|m| m.maps).unwrap_or_default();
            // Le verre et ce qui est mélangé laissent passer la lumière.
            if maps.see_through() && emissive == [0.0; 3] {
                continue;
            }
            let glow = maps
                .emissive
                .and_then(|e| Some((model.images.get(e.image)?, e.place)));
            for tri in mesh.indices.as_chunks::<3>().0 {
                let v: Vec<_> = tri
                    .iter()
                    .filter_map(|&i| mesh.vertices.get(i as usize))
                    .collect();
                if v.len() != 3 {
                    continue;
                }
                let p = [
                    Vec3::from(v[0].position),
                    Vec3::from(v[1].position),
                    Vec3::from(v[2].position),
                ];
                let uv = [
                    Vec2::from(v[0].uv),
                    Vec2::from(v[1].uv),
                    Vec2::from(v[2].uv),
                ];
                let detail = tri.map(|i| mesh.detail.get(i as usize).copied());
                let place = |place: UvPlace, w: [f32; 3]| {
                    let corner = |k: usize| match (place.set, detail[k]) {
                        (1, Some(d)) => Vec2::from(d.uv),
                        _ => uv[k],
                    };
                    let at = corner(0) * w[0] + corner(1) * w[1] + corner(2) * w[2];
                    Vec2::from(place.apply(at.into()))
                };
                voxels.add(p, emissive != [0.0; 3], |w| {
                    let mut rgb = match texture {
                        Some(image) => sample_srgb(image, place(maps.color_place, w)),
                        None => [1.0; 3],
                    };
                    if let [Some(a), Some(b), Some(c)] = detail {
                        let [a, b, c] = [a.color(), b.color(), c.color()];
                        for k in 0..3 {
                            rgb[k] *= a[k] * w[0] + b[k] * w[1] + c[k] * w[2];
                        }
                    }
                    let light =
                        glow.map_or([1.0; 3], |(image, at)| sample_srgb(image, place(at, w)));
                    [
                        [rgb[0] * base[0], rgb[1] * base[1], rgb[2] * base[2]],
                        std::array::from_fn(|k| emissive[k] * light[k]),
                    ]
                });
            }
        }
        voxels.finish(0.0)
    }

    /// Phase 73 : champ d'une liste de triangles à couleurs linéaires par sommet (modèles
    /// Maille). Un voxel qui contient moins de `min_area` (en faces de voxel) de surface reste
    /// vide : un feuillage laisse passer la lumière entre ses feuilles isolées.
    #[must_use]
    pub(crate) fn from_triangles(
        triangles: impl Iterator<Item = [(Vec3, [f32; 3]); 3]> + Clone,
        min_area: f32,
    ) -> Option<Self> {
        let (min, max) = triangles
            .clone()
            .flatten()
            .map(|(p, _)| (p, p))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        let mut voxels = Voxels::new(min, max);
        for t in triangles {
            voxels.add(t.map(|v| v.0), false, |w| {
                let color = std::array::from_fn(|k| (0..3).map(|i| w[i] * t[i].1[k]).sum());
                [color, [0.0; 3]]
            });
        }
        voxels.finish(min_area)
    }

    /// Distance (unités du modèle) au voxel le plus proche du point `p` (repère du modèle),
    /// pour les tests et l'outil de diagnostic. Hors de la boîte : distance à la boîte.
    #[must_use]
    pub fn distance(&self, p: Vec3) -> f32 {
        let g = (p - self.origin) / self.voxel - Vec3::splat(0.5);
        let max = Vec3::new(
            self.dims[0] as f32 - 1.0,
            self.dims[1] as f32 - 1.0,
            self.dims[2] as f32 - 1.0,
        );
        let c = g.clamp(Vec3::ZERO, max);
        let outside = (g - c).length();
        let c = c.round().as_uvec3();
        let k = (c.x + self.dims[0] * (c.y + self.dims[1] * c.z)) as usize;
        let code = self.data[k] >> 24;
        let d = if code < SIGNED_FROM {
            code as f32 / DIST_STEPS_PER_VOXEL
        } else {
            ((code as f32 - SIGNED_ZERO) / SIGNED_STEPS).abs()
        };
        outside.max(d - outside) * self.voxel
    }

    /// Mots pris dans le tampon du GPU.
    pub(super) fn words(&self) -> usize {
        self.data.len() + self.emission.len()
    }

    /// Même champ en voxels deux fois plus gros, soit huit fois moins de mots : chaque voxel lit
    /// la distance en son centre, au coin commun de huit anciens.
    #[must_use]
    pub(super) fn coarser(&self) -> Self {
        let dims = self.dims.map(|n| n.div_ceil(2));
        let count = (dims[0] * dims[1] * dims[2]) as usize;
        let mut data = Vec::with_capacity(count);
        let mut emission = Vec::with_capacity(if self.emission.is_empty() { 0 } else { count });
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let cells: [usize; 8] = std::array::from_fn(|i| {
                        let at = |v: u32, axis: usize| {
                            (2 * v + (i as u32 >> axis & 1)).min(self.dims[axis] - 1)
                        };
                        (at(x, 0) + self.dims[0] * (at(y, 1) + self.dims[1] * at(z, 2))) as usize
                    });
                    let codes = cells.map(|k| self.data[k] >> 24);
                    let signed = codes.iter().all(|c| *c >= SIGNED_FROM);
                    let distance = codes.map(|c| match c {
                        c if c < SIGNED_FROM => c as f32 / DIST_STEPS_PER_VOXEL,
                        c if signed => (c as f32 - SIGNED_ZERO) / SIGNED_STEPS,
                        c => ((c as f32 - SIGNED_ZERO) / SIGNED_STEPS).abs(),
                    });
                    // Moyenne des huit, en nouveaux voxels.
                    let d = distance.iter().sum::<f32>() / 16.0;
                    let q = if signed {
                        (d * SIGNED_STEPS + SIGNED_ZERO)
                            .round()
                            .clamp(SIGNED_FROM as f32, 255.0)
                    } else {
                        (d * DIST_STEPS_PER_VOXEL)
                            .round()
                            .clamp(0.0, (SIGNED_FROM - 1) as f32)
                    };
                    let nearest = (0..8)
                        .min_by(|a, b| distance[*a].abs().total_cmp(&distance[*b].abs()))
                        .map_or(cells[0], |i| cells[i]);
                    data.push((self.data[nearest] & 0x00FF_FFFF) | ((q as u32) << 24));
                    if let Some(light) = self.emission.get(nearest) {
                        emission.push(*light);
                    }
                }
            }
        }
        Self {
            origin: self.origin,
            voxel: self.voxel * 2.0,
            dims,
            data,
            emission,
            surface_voxels: self.surface_voxels.div_ceil(4),
        }
    }
}

/// Grossit les plus grands champs jusqu'à ce que tous tiennent dans `most` mots : une région de
/// 4 km² a 64 morceaux de terrain de 4 Mo, plus que ce qu'une carte graphique lit d'un tenant.
pub(super) fn fit(fields: &mut [&mut MeshField], most: usize) {
    let mut total: usize = fields.iter().map(|f| f.words()).sum();
    while total > most {
        let Some(largest) = fields.iter_mut().max_by_key(|f| f.words()) else {
            return;
        };
        let before = largest.words();
        let smaller = largest.coarser();
        if smaller.words() >= before {
            return;
        }
        total = total - before + smaller.words();
        **largest = smaller;
    }
}

/// Voxelisation d'un modèle en cours.
struct Voxels {
    origin: Vec3,
    voxel: f32,
    dims: [u32; 3],
    /// Couleur accumulée par voxel touché (somme RGB, nombre d'échantillons).
    color: Vec<[f32; 4]>,
    /// Lumière émise accumulée par voxel touché ; vide tant que rien n'émet.
    emission: Vec<[f32; 4]>,
    /// Surface par voxel (en faces de voxel).
    area: Vec<f32>,
    /// Surface qui traverse chaque voxel d'un grand modèle ; vide pour les autres.
    sheets: Vec<Sheet>,
    /// Modèle bien plus mince qu'un voxel sur un axe (sol, dalle, panneau) : cet axe et la
    /// demi-épaisseur en voxels.
    thin: Option<(usize, f32)>,
}

/// Morceau de surface dans un voxel : sommes pondérées par l'aire.
#[derive(Clone, Copy, Default)]
struct Sheet {
    point: Vec3,
    normal: Vec3,
    area: f32,
}

impl Voxels {
    fn new(min: Vec3, max: Vec3) -> Self {
        let extent = (max - min).max(Vec3::splat(1e-4));
        let mut voxel = (extent.max_element() / FIELD_MAX_RES as f32).max(1e-4);
        let large = voxel > COARSE_VOXEL;
        if large {
            let fits = |v: f32| {
                let n = (extent / v).ceil().max(Vec3::ONE) + Vec3::splat(2.0 * PAD as f32);
                n.x * n.y * n.z <= LARGE_FIELD
            };
            let coarse = voxel;
            voxel = COARSE_VOXEL;
            while voxel < coarse && !fits(voxel) {
                voxel *= 1.05;
            }
            voxel = voxel.min(coarse);
        }
        let inner = (extent / voxel).ceil().as_uvec3().max(glam::UVec3::ONE);
        let most = if large {
            u32::MAX - 2 * PAD
        } else {
            FIELD_MAX_RES
        };
        let dims = inner.to_array().map(|n| n.min(most) + 2 * PAD);
        let count = (dims[0] * dims[1] * dims[2]) as usize;
        // Grille centrée sur le modèle : un grand sol plat n'occupe qu'un voxel en hauteur, et
        // ce voxel est vu comme une surface en son centre. Calée sur le bas de la boîte, la
        // surface d'un sol de 120 m montait de 1,9 m : tout ce qui était plus bas se
        // croyait dans le sol et ne recevait plus de lumière indirecte (phase 105).
        let size = glam::UVec3::from_array(dims).as_vec3() * voxel;
        let thin = (0..3)
            .map(|axis| (axis, extent[axis] / voxel * 0.5))
            .find(|(_, half)| *half < 0.25);
        Self {
            origin: (min + max - size) * 0.5,
            voxel,
            dims,
            color: vec![[0.0; 4]; count],
            emission: Vec::new(),
            area: vec![0.0; count],
            sheets: if large && thin.is_none() {
                vec![Sheet::default(); count]
            } else {
                Vec::new()
            },
            thin,
        }
    }

    fn index(&self, p: Vec3) -> Option<usize> {
        let g = ((p - self.origin) / self.voxel).floor();
        if g.min_element() < 0.0 {
            return None;
        }
        let g = g.as_uvec3();
        let dims = self.dims;
        if g.x >= dims[0] || g.y >= dims[1] || g.z >= dims[2] {
            return None;
        }
        Some((g.x + dims[0] * (g.y + dims[1] * g.z)) as usize)
    }

    /// Ajoute un triangle ; `rgb` : couleur linéaire aux poids barycentriques donnés.
    /// `emissive` : lumière qu'il émet.
    /// Ajoute un triangle ; `look` : couleur et émission en un point (barycentriques), `glows` :
    /// il émet.
    fn add(&mut self, p: [Vec3; 3], glows: bool, look: impl Fn([f32; 3]) -> [[f32; 3]; 2]) {
        if glows && self.emission.is_empty() {
            // Ce qui est déjà ajouté n'émet pas : il compte pour zéro dans la moyenne.
            self.emission = self.color.iter().map(|c| [0.0, 0.0, 0.0, c[3]]).collect();
        }
        let longest = (p[1] - p[0])
            .length()
            .max((p[2] - p[1]).length())
            .max((p[0] - p[2]).length());
        // Échantillons tous les demi-voxels sur le triangle (barycentriques).
        let n = ((longest / (self.voxel * 0.5)).ceil() as u32).clamp(1, 512);
        let samples = ((n + 1) * (n + 2) / 2) as f32;
        let normal = (p[1] - p[0]).cross(p[2] - p[0]) * 0.5 / (self.voxel * self.voxel * samples);
        let area = normal.length();
        for i in 0..=n {
            for j in 0..=(n - i) {
                let a = i as f32 / n as f32;
                let b = j as f32 / n as f32;
                let c = 1.0 - a - b;
                let at = p[0] * c + p[1] * a + p[2] * b;
                let Some(k) = self.index(at) else {
                    continue;
                };
                let [rgb, emissive] = look([c, a, b]);
                let cell = &mut self.color[k];
                for (sum, x) in cell.iter_mut().zip(rgb) {
                    *sum += x;
                }
                cell[3] += 1.0;
                if let Some(cell) = self.emission.get_mut(k) {
                    for (sum, x) in cell.iter_mut().zip(emissive) {
                        *sum += x;
                    }
                    cell[3] += 1.0;
                }
                self.area[k] += area;
                if let Some(sheet) = self.sheets.get_mut(k) {
                    sheet.point += at * area;
                    sheet.normal += normal;
                    sheet.area += area;
                }
            }
        }
    }

    /// Distance signée (voxels) du centre du voxel `k` à la surface, quand elle est presque plane
    /// autour de lui : un terrain passe alors à sa vraie hauteur, au lieu d'épaissir d'un
    /// demi-voxel de chaque côté. `None` : murs minces, angles, surface trop loin.
    fn signed_distance(&self, k: usize) -> Option<f32> {
        if self.sheets.is_empty() {
            return None;
        }
        let [nx, ny, nz] = self.dims.map(|d| d as usize);
        let (x, y, z) = (k % nx, (k / nx) % ny, k / (nx * ny));
        let near = |v: usize, n: usize| v.saturating_sub(1)..(v + 2).min(n);
        let around = || {
            near(z, nz)
                .flat_map(move |c| near(y, ny).map(move |b| (b, c)))
                .flat_map(move |(b, c)| near(x, nx).map(move |a| a + nx * (b + ny * c)))
                .map(|i| &self.sheets[i])
                .filter(|s| s.area > 0.0)
        };
        let mut all = Sheet::default();
        for s in around() {
            all.point += s.point;
            all.normal += s.normal;
            all.area += s.area;
        }
        // Moins d'une face de voxel : un objet isolé. Normales qui se contredisent : un mur vu
        // des deux côtés, un angle.
        let normal = all.normal.length();
        if all.area < 1.0 || normal < 0.9 * all.area {
            return None;
        }
        let n = all.normal / normal;
        let middle = all.point / all.area;
        let uneven =
            around().any(|s| ((s.point / s.area - middle).dot(n) / self.voxel).abs() > 0.5);
        if uneven {
            return None;
        }
        let center = self.origin
            + (glam::UVec3::new(x as u32, y as u32, z as u32).as_vec3() + Vec3::splat(0.5))
                * self.voxel;
        // Les morceaux les plus proches comptent plus : la surface peut être un peu courbe.
        let (mut sum, mut weight) = (0.0, 0.0);
        for s in around() {
            let to = (center - s.point / s.area) / self.voxel;
            let w = s.area / (0.05 + (to - n * to.dot(n)).length_squared());
            sum += to.dot(n) * w;
            weight += w;
        }
        Some(sum / weight)
    }

    /// Distances et couleurs ; `min_area` : voir [`MeshField::from_triangles`].
    fn finish(mut self, min_area: f32) -> Option<MeshField> {
        let dims = self.dims;
        if min_area > 0.0 && self.area.iter().any(|a| *a >= min_area) {
            for (cell, area) in self.color.iter_mut().zip(&self.area) {
                if *area < min_area {
                    *cell = [0.0; 4];
                }
            }
            for (cell, area) in self.emission.iter_mut().zip(&self.area) {
                if *area < min_area {
                    *cell = [0.0; 4];
                }
            }
        }
        let occupied: Vec<bool> = self.color.iter().map(|c| c[3] > 0.0).collect();
        let surface_voxels = occupied.iter().filter(|o| **o).count() as u32;
        if surface_voxels == 0 {
            return None;
        }
        let dist2 = distance_transform(&occupied, dims);
        // Couleur de la surface la plus proche (tous les voxels : une instance très aplatie
        // lit le champ loin de la surface du modèle).
        let nearest = nearest_colors(&self.color, dims);
        let data = dist2
            .iter()
            .zip(&nearest)
            .enumerate()
            .map(|(k, (d2, rgb))| {
                // La surface traverse le voxel touché, on ne sait pas où : on retire un
                // demi-voxel. Un modèle mince passe au centre de sa couche : au-dessus et
                // au-dessous, la distance est connue. Sans cela, l'air juste au-dessus d'un
                // grand sol paraissait deux fois plus près de lui, donc dans le sol une fois
                // la surface épaissie, et le pied des murs restait sans lumière.
                let layer = |axis: usize| match axis {
                    0 => k as u32 % dims[0],
                    1 => (k as u32 / dims[0]) % dims[1],
                    _ => k as u32 / (dims[0] * dims[1]),
                };
                let inset = match self.thin {
                    Some((axis, half)) if layer(axis) != dims[axis] / 2 => half,
                    _ => 0.5,
                };
                let d = (d2.sqrt() - inset).max(0.0);
                let near = if *d2 < 3.5 {
                    self.signed_distance(k)
                } else {
                    None
                };
                let q = match near {
                    Some(d) => (d * SIGNED_STEPS + SIGNED_ZERO)
                        .round()
                        .clamp(SIGNED_FROM as f32, 255.0),
                    None => (d * DIST_STEPS_PER_VOXEL)
                        .round()
                        .clamp(0.0, (SIGNED_FROM - 1) as f32),
                } as u32;
                to_u8(rgb[0]) | (to_u8(rgb[1]) << 8) | (to_u8(rgb[2]) << 16) | (q << 24)
            })
            .collect();
        Some(MeshField {
            origin: self.origin,
            voxel: self.voxel,
            dims,
            data,
            emission: if self.emission.is_empty() {
                Vec::new()
            } else {
                nearest_colors(&self.emission, dims)
                    .into_iter()
                    .map(pack_rgb9e5)
                    .collect()
            },
            surface_voxels,
        })
    }
}

/// Couleur HDR en un mot (rgb9e5) : même code que `lueur_pack_rgb9e5` (common.wgsl).
fn pack_rgb9e5(c: [f32; 3]) -> u32 {
    let c = c.map(|v| v.clamp(0.0, 65408.0));
    let max = c[0].max(c[1]).max(c[2]);
    if max < 1e-7 {
        return 0;
    }
    let mut exponent = (max.log2().floor() as i32 + 1).max(-16);
    if (max * 2f32.powi(9 - exponent)).round() > 511.0 {
        exponent += 1;
    }
    let scale = 2f32.powi(9 - exponent);
    let [r, g, b] = c.map(|v| ((v * scale).round() as u32).min(511));
    r | (g << 9) | (b << 18) | (((exponent + 15).clamp(0, 31) as u32) << 27)
}

fn to_u8(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// Couleur linéaire d'une image sRGB au point UV (plus proche voisin, répétée).
fn sample_srgb(image: &crate::ImageData, uv: Vec2) -> [f32; 3] {
    let (w, h) = (image.width().max(1), image.height().max(1));
    let u = uv.x - uv.x.floor();
    let v = uv.y - uv.y.floor();
    let x = ((u * w as f32) as u32).min(w - 1);
    let y = ((v * h as f32) as u32).min(h - 1);
    let i = ((y * w + x) * 4) as usize;
    let px = image.rgba().get(i..i + 3).unwrap_or(&[255, 255, 255]);
    let lin = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [lin(px[0]), lin(px[1]), lin(px[2])]
}

/// Couleur de la surface la plus proche pour chaque voxel : parcours en largeur depuis les
/// voxels touchés (26 voisins), chaque voxel prend la couleur de celui qui l'atteint.
fn nearest_colors(color: &[[f32; 4]], dims: [u32; 3]) -> Vec<[f32; 3]> {
    let [nx, ny, nz] = dims.map(|d| d as i32);
    let mut out = vec![[0.0f32; 3]; color.len()];
    let mut seen = vec![false; color.len()];
    let mut queue = std::collections::VecDeque::new();
    for (k, c) in color.iter().enumerate() {
        if c[3] > 0.0 {
            out[k] = [c[0] / c[3], c[1] / c[3], c[2] / c[3]];
            seen[k] = true;
            queue.push_back(k);
        }
    }
    while let Some(k) = queue.pop_front() {
        let k32 = k as i32;
        let (x, y, z) = (k32 % nx, (k32 / nx) % ny, k32 / (nx * ny));
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (a, b, c) = (x + dx, y + dy, z + dz);
                    if a < 0 || b < 0 || c < 0 || a >= nx || b >= ny || c >= nz {
                        continue;
                    }
                    let n = (a + nx * (b + ny * c)) as usize;
                    if !seen[n] {
                        seen[n] = true;
                        out[n] = out[k];
                        queue.push_back(n);
                    }
                }
            }
        }
    }
    out
}

/// Distance euclidienne au carré (en voxels) au voxel occupé le plus proche, exacte, en
/// trois passes séparables (Felzenszwalb & Huttenlocher).
fn distance_transform(occupied: &[bool], dims: [u32; 3]) -> Vec<f32> {
    const INF: f32 = 1e20;
    let [nx, ny, nz] = dims.map(|d| d as usize);
    let mut d: Vec<f32> = occupied
        .iter()
        .map(|o| if *o { 0.0 } else { INF })
        .collect();
    let mut line = Vec::new();
    let mut out = Vec::new();
    // Axe X.
    for z in 0..nz {
        for y in 0..ny {
            let start = nx * (y + ny * z);
            line.clear();
            line.extend_from_slice(&d[start..start + nx]);
            edt_1d(&line, &mut out);
            d[start..start + nx].copy_from_slice(&out);
        }
    }
    // Axe Y.
    for z in 0..nz {
        for x in 0..nx {
            line.clear();
            line.extend((0..ny).map(|y| d[x + nx * (y + ny * z)]));
            edt_1d(&line, &mut out);
            for (y, v) in out.iter().enumerate() {
                d[x + nx * (y + ny * z)] = *v;
            }
        }
    }
    // Axe Z.
    for y in 0..ny {
        for x in 0..nx {
            line.clear();
            line.extend((0..nz).map(|z| d[x + nx * (y + ny * z)]));
            edt_1d(&line, &mut out);
            for (z, v) in out.iter().enumerate() {
                d[x + nx * (y + ny * z)] = *v;
            }
        }
    }
    d
}

/// Transformée de distance 1D (enveloppe inférieure de paraboles).
fn edt_1d(f: &[f32], out: &mut Vec<f32>) {
    let n = f.len();
    out.clear();
    out.resize(n, 0.0);
    if n == 0 {
        return;
    }
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    let mut k = 0usize;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        loop {
            let p = v[k];
            let s =
                ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                // k == 0 : la nouvelle parabole remplace la première.
                v[0] = q;
                z[1] = f32::INFINITY;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f32::INFINITY;
            break;
        }
    }
    let mut k = 0usize;
    for (q, o) in out.iter_mut().enumerate() {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        let dq = q as f32 - p as f32;
        *o = dq * dq + f[p];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edt_matches_brute_force() {
        let f = [1e20, 0.0, 1e20, 1e20, 1e20, 0.0, 1e20];
        let mut out = Vec::new();
        edt_1d(&f, &mut out);
        assert_eq!(out, vec![1.0, 0.0, 1.0, 4.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn flat_ground_field_is_centered_on_the_ground() {
        let plane = ModelData::plane(60.0, [0.5, 0.5, 0.5, 1.0]);
        let field = MeshField::from_model(&plane).expect("champ du sol");
        let grid = |p: Vec3| ((p - field.origin) / field.voxel).y;
        // Le sol passe au centre de son voxel, à mi-hauteur de la grille.
        assert!((grid(Vec3::ZERO) - field.dims[1] as f32 * 0.5).abs() < 1e-3);
        // Même distance au-dessus et au-dessous.
        let h = Vec3::Y * field.voxel;
        assert!((field.distance(h) - field.distance(-h)).abs() < 1e-3);
        // Un voxel au-dessus du sol : la vraie distance, à un quart de voxel près.
        assert!((field.distance(h) - field.voxel).abs() <= 0.25 * field.voxel);
    }

    /// Terrain de 512 m : un personnage debout dessus n'est pas dans le sol.
    #[test]
    fn large_ground_keeps_its_height() {
        let height = |x: f32, z: f32| (x * 0.02).sin() * 6.0 + (z * 0.03).cos() * 4.0;
        let corner = |i: u32, j: u32| {
            let (x, z) = (i as f32 * 4.0 - 256.0, j as f32 * 4.0 - 256.0);
            Vec3::new(x, height(x, z), z)
        };
        let white = |p: Vec3| (p, [1.0; 3]);
        let quads = (0..128).flat_map(|i| (0..128).map(move |j| (i, j)));
        let triangles: Vec<_> = quads
            .flat_map(|(i, j)| {
                let [a, b, c, d] = [
                    corner(i, j),
                    corner(i, j + 1),
                    corner(i + 1, j),
                    corner(i + 1, j + 1),
                ];
                [[a, b, c], [c, b, d]].map(|t| t.map(white))
            })
            .collect();
        let field =
            MeshField::from_triangles(triangles.into_iter(), 0.0).expect("champ du terrain");
        assert!(field.data.len() <= LARGE_FIELD as usize);
        assert!(field.voxel < 3.0, "voxel : {}", field.voxel);
        let mut worst = 0.0f32;
        for (k, word) in field.data.iter().enumerate() {
            let code = word >> 24;
            if code < SIGNED_FROM {
                continue;
            }
            let [nx, ny, _] = field.dims.map(|d| d as usize);
            let cell = glam::UVec3::new(
                (k % nx) as u32,
                ((k / nx) % ny) as u32,
                (k / (nx * ny)) as u32,
            );
            let p = field.origin + (cell.as_vec3() + Vec3::splat(0.5)) * field.voxel;
            if p.x.abs() > 250.0 || p.z.abs() > 250.0 {
                continue;
            }
            let found = (code as f32 - SIGNED_ZERO) / SIGNED_STEPS * field.voxel;
            worst = worst.max((found - (p.y - height(p.x, p.z))).abs());
        }
        assert!(worst < 0.25 * field.voxel, "écart : {worst} m");
        // Aucun voxel du sol n'est resté dans l'ancien code, qui l'épaissit.
        assert!(field.data.iter().filter(|w| *w >> 24 == 0).count() < 200);

        // Trop de terrains pour la carte : ils grossissent tour à tour, à la même hauteur.
        let mut many = vec![field.clone(); 4];
        let most = field.words() * 2;
        fit(&mut many.iter_mut().collect::<Vec<_>>(), most);
        assert!(many.iter().map(MeshField::words).sum::<usize>() <= most);
        let coarse = many.iter().find(|f| f.voxel > field.voxel).unwrap();
        assert_eq!(coarse.voxel, 2.0 * field.voxel);
        for i in 0..200 {
            let (x, z) = ((i * 37 % 480) as f32 - 240.0, (i * 91 % 480) as f32 - 240.0);
            let on = coarse.distance(Vec3::new(x, height(x, z), z));
            assert!(on < 0.75 * coarse.voxel, "({x}, {z}) à {on} m du sol");
        }
    }

    #[test]
    fn cube_field_is_zero_on_faces_and_grows_inside() {
        let cube = ModelData::cube(1.0, [0.5, 0.25, 0.125, 1.0]);
        let field = MeshField::from_model(&cube).expect("champ du cube");
        assert!(field.dims.iter().all(|d| *d <= FIELD_MAX_RES + 2));
        // Sur une face : distance nulle ; au centre (cube creux) : environ la demi-largeur.
        assert!(field.distance(Vec3::new(0.5, 0.0, 0.0)) < field.voxel);
        let center = field.distance(Vec3::ZERO);
        assert!(
            (center - 0.5).abs() < 2.0 * field.voxel,
            "centre : {center}"
        );
        // Hors de la boîte : au moins la distance à la boîte.
        assert!(field.distance(Vec3::new(3.0, 0.0, 0.0)) >= 2.4);
        // Couleur de la surface gardée dans l'octet R/G/B.
        let face = field
            .data
            .iter()
            .find(|v| (*v >> 24) == 0)
            .copied()
            .unwrap_or(0);
        assert_eq!(face & 0xFF, 128);
        assert_eq!((face >> 8) & 0xFF, 64);
    }

    #[test]
    fn flat_plane_gets_a_thin_field() {
        let plane = ModelData::plane(4.0, [1.0, 1.0, 1.0, 1.0]);
        let field = MeshField::from_model(&plane).expect("champ du plan");
        assert_eq!(field.dims[1], 1 + 2 * PAD);
        assert!(field.surface_voxels > 100);
    }
}
