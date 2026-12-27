//! Peinture de textures : couches (herbe, roche, sable, terre, neige, route) avec un poids
//! par échantillon, règles automatiques (pente, altitude) et couleur cuite.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::brush::Falloff;
use crate::noise::Fbm;
use crate::{Heightmap, TerrainError};

/// Nombre maximal de couches (deux PNG RGBA de poids).
pub const MAX_LAYERS: usize = 8;

/// Une couche de texture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerDef {
    /// Nom (ex. `grass`).
    pub name: String,
    /// Couleur sRGB (0 à 1) utilisée par la cuisson.
    pub color: [f32; 3],
}

/// Couches par défaut : herbe, roche, sable, terre, neige, route.
#[must_use]
pub fn default_layers() -> Vec<LayerDef> {
    [
        ("grass", [0.30, 0.47, 0.17]),
        ("rock", [0.46, 0.43, 0.40]),
        ("sand", [0.80, 0.72, 0.52]),
        ("dirt", [0.43, 0.33, 0.22]),
        ("snow", [0.94, 0.95, 0.98]),
        ("road", [0.36, 0.34, 0.31]),
    ]
    .into_iter()
    .map(|(name, color)| LayerDef {
        name: name.to_owned(),
        color,
    })
    .collect()
}

/// Règles de peinture automatique.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PaintRules {
    /// Altitude (m) au-dessus de laquelle la neige apparaît.
    pub snow_line: f32,
    /// Largeur (m) de la transition vers la neige.
    pub snow_blend: f32,
    /// Pente (degrés) à partir de laquelle la roche domine.
    pub rock_slope: f32,
    /// Hauteur (m) au-dessus de l'eau couverte de sable (plages, berges).
    pub beach_height: f32,
}

impl Default for PaintRules {
    fn default() -> Self {
        Self {
            snow_line: 10_000.0,
            snow_blend: 40.0,
            rock_slope: 34.0,
            beach_height: 2.5,
        }
    }
}

/// Poids des couches par échantillon (somme = 255).
#[derive(Debug, Clone, PartialEq)]
pub struct Layers {
    defs: Vec<LayerDef>,
    cols: usize,
    rows: usize,
    weights: Vec<u8>,
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Layers {
    /// Couches `defs` sur une grille `cols × rows`, tout sur la première couche.
    ///
    /// # Errors
    /// Aucune couche, plus de [`MAX_LAYERS`] ou noms en double.
    pub fn new(defs: Vec<LayerDef>, cols: usize, rows: usize) -> Result<Self, TerrainError> {
        if defs.is_empty() || defs.len() > MAX_LAYERS {
            return Err(TerrainError::Invalid(format!(
                "{} couches : de 1 à {MAX_LAYERS} attendues",
                defs.len()
            )));
        }
        for (k, d) in defs.iter().enumerate() {
            if defs[..k].iter().any(|o| o.name == d.name) {
                return Err(TerrainError::Invalid(format!(
                    "couche « {} » en double",
                    d.name
                )));
            }
        }
        let n = defs.len();
        let mut weights = vec![0; cols * rows * n];
        for s in weights.chunks_exact_mut(n) {
            s[0] = 255;
        }
        Ok(Self {
            defs,
            cols,
            rows,
            weights,
        })
    }

    /// Reconstruit à partir de poids bruts (`n` octets par échantillon).
    ///
    /// # Errors
    /// Taille des données incohérente.
    pub fn from_weights(
        defs: Vec<LayerDef>,
        cols: usize,
        rows: usize,
        weights: Vec<u8>,
    ) -> Result<Self, TerrainError> {
        let mut layers = Self::new(defs, cols, rows)?;
        if weights.len() != layers.weights.len() {
            return Err(TerrainError::Invalid(format!(
                "poids de couches : {} octets reçus, {} attendus",
                weights.len(),
                layers.weights.len()
            )));
        }
        layers.weights = weights;
        Ok(layers)
    }

    /// Définitions des couches.
    #[must_use]
    pub fn defs(&self) -> &[LayerDef] {
        &self.defs
    }

    /// Poids bruts (`defs().len()` octets par échantillon, ligne par ligne).
    #[must_use]
    pub fn raw(&self) -> &[u8] {
        &self.weights
    }

    /// Indice de la couche `name`.
    ///
    /// # Errors
    /// Couche inconnue (avec la liste des couches existantes).
    pub fn index(&self, name: &str) -> Result<usize, TerrainError> {
        self.defs
            .iter()
            .position(|d| d.name == name)
            .ok_or_else(|| {
                TerrainError::Invalid(format!(
                    "couche « {name} » inconnue ; couches existantes : {}",
                    self.defs
                        .iter()
                        .map(|d| d.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })
    }

    /// Donne à une couche une part (0 à 1) par échantillon ; les autres se partagent le reste.
    ///
    /// # Errors
    /// Couche inconnue.
    pub fn set_share(
        &mut self,
        name: &str,
        share: impl Fn(usize) -> f32,
    ) -> Result<(), TerrainError> {
        let (layer, n) = (self.index(name)?, self.n());
        for at in 0..self.cols * self.rows {
            let part = share(at).clamp(0.0, 1.0);
            let own = &self.weights[at * n..(at + 1) * n];
            let others: f32 = (own.iter().enumerate())
                .filter(|(k, _)| *k != layer)
                .map(|(_, w)| f32::from(*w))
                .sum();
            let w: Vec<f32> = (own.iter().enumerate())
                .map(|(k, w)| match (k == layer, others > 0.0) {
                    (true, _) => part,
                    (false, true) => f32::from(*w) / others * (1.0 - part),
                    (false, false) => (1.0 - part) / (n - 1).max(1) as f32,
                })
                .collect();
            self.set_sample(at % self.cols, at / self.cols, &w);
        }
        Ok(())
    }

    /// Passe une part (0 à 1) d'une couche à une autre.
    ///
    /// # Errors
    /// Couche inconnue.
    pub fn swap_part(&mut self, from: &str, to: &str, part: f32) -> Result<(), TerrainError> {
        let (from, to, n) = (self.index(from)?, self.index(to)?, self.n());
        for w in self.weights.chunks_exact_mut(n) {
            let moved = (f32::from(w[from]) * part.clamp(0.0, 1.0)) as u8;
            w[from] -= moved;
            w[to] += moved;
        }
        Ok(())
    }

    /// Change la couleur d'une couche existante.
    pub fn set_color(&mut self, name: &str, color: [f32; 3]) {
        if let Some(def) = self.defs.iter_mut().find(|d| d.name == name) {
            def.color = color;
        }
    }

    /// Indice de la couche `name`, ajoutée avec sa couleur si elle manque.
    ///
    /// # Errors
    /// Déjà [`MAX_LAYERS`] couches.
    pub fn ensure(&mut self, name: &str, color: [f32; 3]) -> Result<usize, TerrainError> {
        if let Ok(k) = self.index(name) {
            return Ok(k);
        }
        let old = self.n();
        if old >= MAX_LAYERS {
            return Err(TerrainError::Invalid(format!(
                "couche « {name} » impossible à ajouter : déjà {MAX_LAYERS} couches"
            )));
        }
        let mut weights = Vec::with_capacity(self.weights.len() / old * (old + 1));
        for sample in self.weights.chunks_exact(old) {
            weights.extend_from_slice(sample);
            weights.push(0);
        }
        self.weights = weights;
        self.defs.push(LayerDef {
            name: name.to_owned(),
            color,
        });
        Ok(old)
    }

    fn n(&self) -> usize {
        self.defs.len()
    }

    /// Poids (0 à 255) de la couche `layer` à l'échantillon (i, j).
    #[must_use]
    pub fn weight(&self, i: usize, j: usize, layer: usize) -> u8 {
        let i = i.min(self.cols - 1);
        let j = j.min(self.rows - 1);
        self.weights
            .get((j * self.cols + i) * self.n() + layer)
            .copied()
            .unwrap_or(0)
    }

    /// Fixe les poids de l'échantillon (i, j) (normalisés pour sommer à 255).
    pub fn set_sample(&mut self, i: usize, j: usize, w: &[f32]) {
        let n = self.n();
        if i >= self.cols || j >= self.rows {
            return;
        }
        let total: f32 = w.iter().take(n).map(|x| x.max(0.0)).sum();
        let base = (j * self.cols + i) * n;
        let out = &mut self.weights[base..base + n];
        if total <= 0.0 {
            out.fill(0);
            out[0] = 255;
            return;
        }
        let mut sum = 0u32;
        let mut best = 0;
        for k in 0..n {
            let v = (w.get(k).copied().unwrap_or(0.0).max(0.0) / total * 255.0).round() as u32;
            out[k] = v.min(255) as u8;
            sum += u32::from(out[k]);
            if out[k] > out[best] {
                best = k;
            }
        }
        // L'arrondi peut laisser ±quelques unités : la couche dominante absorbe l'écart.
        let fixed = i64::from(out[best]) + 255 - i64::from(sum);
        out[best] = fixed.clamp(0, 255) as u8;
    }

    /// Poids normalisés (somme 1) interpolés en (x, z), selon la géométrie de `map`.
    #[must_use]
    pub fn weights_at(&self, map: &Heightmap, x: f32, z: f32) -> Vec<f32> {
        let g = map.grid_coords(x, z);
        let gx = g.x.clamp(0.0, (self.cols - 1) as f32);
        let gz = g.y.clamp(0.0, (self.rows - 1) as f32);
        let (i, j) = (gx.floor() as usize, gz.floor() as usize);
        let (fx, fz) = (gx - i as f32, gz - j as f32);
        let (i1, j1) = ((i + 1).min(self.cols - 1), (j + 1).min(self.rows - 1));
        (0..self.n())
            .map(|k| {
                let w = |a, b| f32::from(self.weight(a, b, k));
                let top = w(i, j) + (w(i1, j) - w(i, j)) * fx;
                let bottom = w(i, j1) + (w(i1, j1) - w(i, j1)) * fx;
                (top + (bottom - top) * fz) / 255.0
            })
            .collect()
    }

    /// Couche dominante en (x, z).
    #[must_use]
    pub fn dominant_at(&self, map: &Heightmap, x: f32, z: f32) -> &str {
        let w = self.weights_at(map, x, z);
        let best = w
            .iter()
            .enumerate()
            .fold(
                (0, -1.0),
                |acc, (k, &v)| if v > acc.1 { (k, v) } else { acc },
            )
            .0;
        &self.defs[best].name
    }

    /// Peint `layer` dans un disque : ajoute `strength` (0 à 1) × atténuation, puis
    /// renormalise. Renvoie le nombre d'échantillons touchés.
    ///
    /// # Errors
    /// Couche inconnue, rayon ou force invalides.
    pub fn paint(
        &mut self,
        map: &Heightmap,
        layer: &str,
        center: Vec2,
        radius: f32,
        strength: f32,
        falloff: Falloff,
    ) -> Result<usize, TerrainError> {
        let k = self.index(layer)?;
        if !(radius.is_finite() && radius > 0.0) || !(0.0..=1.0).contains(&strength) {
            return Err(TerrainError::Invalid(format!(
                "peinture : rayon {radius} m (> 0) et force {strength} (de 0 à 1) attendus"
            )));
        }
        let Some((i0, j0, i1, j1)) = map.sample_rect(center.x, center.y, radius) else {
            return Ok(0);
        };
        let mut touched = 0;
        let n = self.n();
        let mut w = vec![0.0; n];
        for j in j0..=j1 {
            for i in i0..=i1 {
                let a = falloff.weight(map.sample_pos(i, j).distance(center) / radius) * strength;
                if a <= 0.0 {
                    continue;
                }
                for (q, slot) in w.iter_mut().enumerate() {
                    let cur = f32::from(self.weight(i, j, q)) / 255.0;
                    *slot = if q == k {
                        cur + (1.0 - cur) * a
                    } else {
                        cur * (1.0 - a)
                    };
                }
                self.set_sample(i, j, &w);
                touched += 1;
            }
        }
        Ok(touched)
    }

    /// Peinture automatique de tout le terrain selon la pente et l'altitude.
    pub fn auto_paint(&mut self, map: &Heightmap, rules: &PaintRules, water_level: f32, seed: u32) {
        let idx = |name: &str| self.defs.iter().position(|d| d.name == name);
        let (grass, rock, sand, dirt, snow) = (
            idx("grass"),
            idx("rock"),
            idx("sand"),
            idx("dirt"),
            idx("snow"),
        );
        let n = self.n();
        let variation = Fbm {
            seed: seed ^ 0x7EA,
            octaves: 4,
            frequency: 1.0 / 90.0,
            lacunarity: 2.0,
            gain: 0.5,
        };
        let mut w = vec![0.0f32; n];
        for j in 0..self.rows {
            for i in 0..self.cols {
                w.fill(0.0);
                let h = map.get(i as isize, j as isize);
                let slope = map.slope_at_sample(i, j);
                let p = map.sample_pos(i, j);
                let v = variation.sample(p);
                let rock_t = smoothstep(
                    rules.rock_slope - 6.0,
                    rules.rock_slope + 4.0,
                    slope + v * 4.0,
                );
                let snow_t = smoothstep(
                    rules.snow_line - rules.snow_blend * 0.5,
                    rules.snow_line + rules.snow_blend * 0.5,
                    h + v * rules.snow_blend * 0.6,
                ) * (1.0 - smoothstep(42.0, 55.0, slope));
                let beach_t = 1.0
                    - smoothstep(
                        water_level + rules.beach_height * 0.6,
                        water_level + rules.beach_height * 1.4,
                        h,
                    );
                let dirt_t = smoothstep(0.15, 0.6, v) * 0.6 + smoothstep(18.0, 30.0, slope) * 0.5;
                let mut add = |slot: Option<usize>, val: f32| {
                    if let Some(s) = slot {
                        w[s] += val;
                    } else if let Some(g) = grass {
                        w[g] += val;
                    }
                };
                let ground = (1.0 - rock_t) * (1.0 - snow_t) * (1.0 - beach_t);
                add(grass, ground * (1.0 - dirt_t).max(0.0));
                add(dirt, ground * dirt_t.min(1.0));
                add(rock, rock_t * (1.0 - snow_t));
                add(snow, snow_t);
                add(sand, beach_t * (1.0 - rock_t) * (1.0 - snow_t));
                if w.iter().all(|x| *x <= 0.0) {
                    w[0] = 1.0;
                }
                self.set_sample(i, j, &w);
            }
        }
    }

    /// Couleur sRGB (0 à 1) mélangée en (x, z), avec une légère variation de teinte.
    #[must_use]
    pub fn color_at(&self, map: &Heightmap, x: f32, z: f32, detail: &Fbm) -> Vec3 {
        let w = self.weights_at(map, x, z);
        let p = Vec2::new(x, z);
        let mut c = Vec3::ZERO;
        for (k, def) in self.defs.iter().enumerate() {
            c += Vec3::from(def.color) * w[k];
        }
        let v = detail.sample(p);
        let fine = detail.sample(p * 7.31 + Vec2::splat(91.0));
        c * (1.0 + v * 0.16 + fine * 0.07)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_stay_normalized_and_paint() {
        let map = Heightmap::flat(Vec2::splat(20.0), 1.0, Vec2::ZERO, 5.0).unwrap();
        let mut layers = Layers::new(default_layers(), map.cols(), map.rows()).unwrap();
        layers
            .paint(
                &map,
                "road",
                Vec2::new(10.0, 10.0),
                4.0,
                1.0,
                Falloff::Constant,
            )
            .unwrap();
        assert_eq!(layers.dominant_at(&map, 10.0, 10.0), "road");
        assert_eq!(layers.dominant_at(&map, 1.0, 1.0), "grass");
        layers
            .paint(
                &map,
                "sand",
                Vec2::new(10.0, 10.0),
                6.0,
                0.5,
                Falloff::Smooth,
            )
            .unwrap();
        for j in 0..map.rows() {
            for i in 0..map.cols() {
                let s: u32 = (0..6).map(|k| u32::from(layers.weight(i, j, k))).sum();
                assert_eq!(s, 255);
            }
        }
        let err = layers
            .paint(&map, "lave", Vec2::ZERO, 1.0, 1.0, Falloff::Smooth)
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("grass, rock, sand, dirt, snow, road"),
            "{err}"
        );
    }

    #[test]
    fn auto_paint_uses_slope_and_altitude() {
        let mut map = Heightmap::flat(Vec2::splat(200.0), 2.0, Vec2::ZERO, 10.0).unwrap();
        for j in 0..map.rows() {
            for i in 0..map.cols() {
                // Plat à gauche, falaise au milieu, haut plateau à droite.
                let x = i as f32 * 2.0;
                let h = if x < 80.0 {
                    10.0
                } else if x < 120.0 {
                    10.0 + (x - 80.0) * 10.0
                } else {
                    410.0
                };
                map.set(i, j, h);
            }
        }
        let mut layers = Layers::new(default_layers(), map.cols(), map.rows()).unwrap();
        let rules = PaintRules {
            snow_line: 300.0,
            ..PaintRules::default()
        };
        layers.auto_paint(&map, &rules, 0.0, 1);
        assert!(["grass", "dirt"].contains(&layers.dominant_at(&map, 30.0, 100.0)));
        assert_eq!(layers.dominant_at(&map, 100.0, 100.0), "rock");
        assert_eq!(layers.dominant_at(&map, 180.0, 100.0), "snow");
    }
}
