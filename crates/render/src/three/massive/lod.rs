//! Préparation des niveaux de détail : fusion des maillages d'un modèle en un maillage à
//! couleurs par sommet, puis simplification automatique par regroupement de sommets.

use std::collections::HashMap;

use glam::Vec3;

use crate::ModelData;

/// Sommet d'un maillage massif : position, normale, couleur (matériau « cuit »).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LodVertex {
    /// Position dans le repère du modèle, en mètres.
    pub position: [f32; 3],
    /// Normale unitaire.
    pub normal: [f32; 3],
    /// Couleur RGBA linéaire (couleur de base du matériau × couleur moyenne de sa texture).
    pub color: [u8; 4],
}

/// Maillage unique d'un niveau de détail (un seul appel de dessin pour tout le modèle).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LodMesh {
    /// Sommets.
    pub vertices: Vec<LodVertex>,
    /// Triangles.
    pub indices: Vec<u32>,
}

impl LodMesh {
    /// Nombre de triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Fusionne tous les maillages de `model`. La couleur de chaque matériau est cuite dans
    /// les sommets ; une texture est remplacée par sa couleur moyenne (suffisant de loin, et
    /// c'est ce qui permet un seul appel de dessin par niveau).
    #[must_use]
    pub fn from_model(model: &ModelData) -> Self {
        let colors: Vec<[u8; 4]> = model
            .materials
            .iter()
            .map(|m| {
                let mut c = m.base_color;
                if let Some(image) = m.base_color_texture.and_then(|i| model.images.get(i)) {
                    let avg = average_linear(image.rgba());
                    for k in 0..3 {
                        c[k] *= avg[k];
                    }
                }
                c[3] = part_alpha(&m.name);
                c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)
            })
            .collect();
        let mut out = Self::default();
        for mesh in &model.meshes {
            let base = out.vertices.len() as u32;
            let color = colors.get(mesh.material).copied().unwrap_or([200; 4]);
            out.vertices
                .extend(mesh.vertices.iter().enumerate().map(|(i, v)| LodVertex {
                    position: v.position,
                    normal: v.normal,
                    color: mesh.detail.get(i).map_or(color, |d| {
                        let own = d.color();
                        std::array::from_fn(|k| match k {
                            3 => color[3],
                            _ => (f32::from(color[k]) * own[k]).round() as u8,
                        })
                    }),
                }));
            out.indices.extend(mesh.indices.iter().map(|i| base + i));
        }
        out
    }

    /// Simplifie le maillage en regroupant les sommets proches sur une grille de `grid`
    /// cellules sur le plus grand côté (méthode « vertex clustering »). Les triangles
    /// dégénérés disparaissent ; deux couleurs différentes ne sont jamais fusionnées, ni deux
    /// normales trop différentes (sinon la pointe d'un cône prendrait une normale verticale et
    /// le niveau simplifié paraîtrait plus clair que le modèle).
    #[must_use]
    pub fn simplified(&self, grid: u32) -> Self {
        let Some((min, max)) = self.bounds() else {
            return self.clone();
        };
        let extent = (max - min).max_element().max(1e-4);
        let cell = extent / grid.max(1) as f32;
        let mut clusters: HashMap<(i32, i32, i32, [u8; 4], u8), u32> = HashMap::new();
        let mut sums: Vec<(Vec3, Vec3, u32, [u8; 4])> = Vec::new();
        let remap: Vec<u32> = self
            .vertices
            .iter()
            .map(|v| {
                let p = (Vec3::from(v.position) - min) / cell;
                let key = (
                    p.x as i32,
                    p.y as i32,
                    p.z as i32,
                    v.color,
                    normal_bin(v.normal),
                );
                let id = *clusters.entry(key).or_insert_with(|| {
                    sums.push((Vec3::ZERO, Vec3::ZERO, 0, v.color));
                    (sums.len() - 1) as u32
                });
                let s = &mut sums[id as usize];
                s.0 += Vec3::from(v.position);
                s.1 += Vec3::from(v.normal);
                s.2 += 1;
                id
            })
            .collect();
        let vertices = sums
            .iter()
            .map(|(p, n, count, color)| LodVertex {
                position: (*p / (*count).max(1) as f32).to_array(),
                normal: n.normalize_or(Vec3::Y).to_array(),
                color: *color,
            })
            .collect();
        let mut indices = Vec::with_capacity(self.indices.len() / 2);
        let mut seen = std::collections::HashSet::new();
        for tri in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| remap[i as usize]);
            if a == b || b == c || a == c {
                continue;
            }
            let mut key = [a, b, c];
            key.sort_unstable();
            if seen.insert(key) {
                indices.extend([a, b, c]);
            }
        }
        Self { vertices, indices }
    }

    /// Assombrit l'intérieur et le dessous du feuillage, que les feuilles du dehors cachent du
    /// ciel, et le bois sous la couronne (phase 162). Le champ entier garde le même coût.
    pub(super) fn shade_crown(&mut self) {
        let is_leaf = |v: &LodVertex| v.color[3] < 230;
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for v in self.vertices.iter().filter(|v| is_leaf(v)) {
            low = low.min(v.position.into());
            high = high.max(v.position.into());
        }
        if low.x > high.x {
            return;
        }
        let (center, half) = (
            (low + high) / 2.0,
            ((high - low) / 2.0).max(Vec3::splat(1e-3)),
        );
        for v in &mut self.vertices {
            let p = Vec3::from(v.position);
            let out = ((p - center) / half).length().min(1.0);
            let up = ((p.y - low.y) / (high.y - low.y).max(1e-3)).clamp(0.0, 1.0);
            let open = if is_leaf(v) || p.y > low.y {
                (0.6 * out * out + 0.5 * up).min(1.0)
            } else {
                0.4
            };
            let light = 0.32 + 0.68 * open;
            for c in &mut v.color[..3] {
                *c = (f32::from(*c) * light).round() as u8;
            }
        }
    }

    /// Boîte englobante (min, max).
    #[must_use]
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.vertices.iter().fold(None, |acc, v| {
            let p = Vec3::from(v.position);
            Some(match acc {
                None => (p, p),
                Some((lo, hi)) => (lo.min(p), hi.max(p)),
            })
        })
    }
}

/// Partie d'une plante d'après le nom du matériau, écrite dans l'opacité (que ce rendu
/// n'utilise pas) : bois et décor 1, feuilles 0,8, fleurs 0,7, fruits 0,6.
fn part_alpha(material: &str) -> f32 {
    let name = material.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["feuil", "leaf", "leaves", "foliage"]) {
        0.8
    } else if has(&["fleur", "flower", "bloom", "petal", "pétale"]) {
        0.7
    } else if has(&["fruit", "grain", "épi"]) {
        0.6
    } else {
        1.0
    }
}

/// Classe d'orientation d'une normale : 8 secteurs autour de Y × haut / côté / bas.
fn normal_bin(n: [f32; 3]) -> u8 {
    let vertical = if n[1] > 0.75 {
        0
    } else if n[1] < -0.75 {
        1
    } else {
        2
    };
    let sector = ((n[2].atan2(n[0]) / std::f32::consts::TAU + 1.0) * 8.0) as u8 % 8;
    if vertical == 2 { 2 + sector } else { vertical }
}

/// Couleur moyenne (linéaire) d'une image RGBA8 sRGB.
fn average_linear(rgba: &[u8]) -> [f32; 3] {
    let to_linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut sum = [0.0f64; 3];
    let mut n = 0u64;
    for px in rgba.as_chunks::<4>().0.iter().step_by(7) {
        if px[3] < 128 {
            continue;
        }
        for k in 0..3 {
            sum[k] += f64::from(to_linear(px[k]));
        }
        n += 1;
    }
    if n == 0 {
        return [1.0; 3];
    }
    sum.map(|s| (s / n as f64) as f32)
}

/// Chaîne de niveaux de détail générée automatiquement depuis un modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct LodChain {
    /// Niveau 0 : maillage complet.
    pub full: LodMesh,
    /// Niveau 1 : maillage simplifié (environ 4 fois moins de triangles visés).
    pub reduced: LodMesh,
    /// Boîte englobante du modèle.
    pub bounds: (Vec3, Vec3),
}

impl LodChain {
    /// Génère les niveaux de `model` ; `None` si le modèle est vide.
    #[must_use]
    pub fn generate(model: &ModelData) -> Option<Self> {
        let full = LodMesh::from_model(model);
        let bounds = full.bounds()?;
        if let Some(level) = model.lods.first() {
            // Le modèle est livré avec sa version simplifiée (arbres, phase 178).
            let reduced = LodMesh::from_model(&ModelData {
                meshes: level.meshes.clone(),
                lods: Vec::new(),
                ..model.clone()
            });
            return Some(Self {
                full,
                reduced,
                bounds,
            });
        }
        let target = (full.triangle_count() / 4).max(12);
        // Grille de plus en plus grossière jusqu'à passer sous la cible.
        let mut reduced = full.clone();
        for grid in [24, 16, 12, 8, 6, 4] {
            let candidate = full.simplified(grid);
            if candidate.indices.is_empty() {
                break;
            }
            reduced = candidate;
            if reduced.triangle_count() <= target {
                break;
            }
        }
        Some(Self {
            full,
            reduced,
            bounds,
        })
    }

    /// Rayon de la sphère englobante (centrée sur le centre de la boîte).
    #[must_use]
    pub fn radius(&self) -> f32 {
        (self.bounds.1 - self.bounds.0).length() * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplification_reduces_triangles_and_keeps_bounds() {
        let tree = ModelData::broadleaf_tree();
        let chain = LodChain::generate(&tree).unwrap();
        assert!(chain.full.triangle_count() > 100);
        assert!(
            chain.reduced.triangle_count() * 2 <= chain.full.triangle_count(),
            "{} → {}",
            chain.full.triangle_count(),
            chain.reduced.triangle_count()
        );
        assert!(chain.reduced.triangle_count() > 0);
        let (lo, hi) = chain.reduced.bounds().unwrap();
        assert!((hi.y - lo.y) > (chain.bounds.1.y - chain.bounds.0.y) * 0.7);
    }

    #[test]
    fn material_colors_are_baked() {
        let cube = ModelData::cube(1.0, [1.0, 0.0, 0.0, 1.0]);
        let mesh = LodMesh::from_model(&cube);
        assert!(mesh.vertices.iter().all(|v| v.color == [255, 0, 0, 255]));
    }
}
