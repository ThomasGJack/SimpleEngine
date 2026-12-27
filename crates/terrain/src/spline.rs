//! Routes et rivières par splines Catmull-Rom dans le plan XZ.
//!
//! La route aplatit le terrain selon un profil lissé (pente longitudinale limitée) et peint
//! la couche `road` ; la rivière creuse un lit sous un niveau d'eau qui ne remonte jamais
//! vers l'aval, et peint ses berges en sable.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::river::net::{RiverBed, Role};
use crate::river::regime;
use crate::{Heightmap, Layers, TerrainError};

/// Type de spline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplineKind {
    /// Route : aplatit et peint.
    Road,
    /// Rivière : creuse un lit, rempli d'eau au rendu.
    River,
}

/// Couleur des galets.
const GRAVEL: [f32; 3] = [0.50, 0.48, 0.44];

/// Pas (m) entre deux niveaux d'eau enregistrés d'une rivière.
pub const RIVER_LEVEL_STEP: f32 = 10.0;

/// Route ou rivière.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainSpline {
    /// Type.
    pub kind: SplineKind,
    /// Points de contrôle (x, z) en mètres ; la courbe passe par chacun.
    pub points: Vec<[f32; 2]>,
    /// Largeur en mètres.
    pub width: f32,
    /// Rivière : profondeur du lit (m) sous le niveau de l'eau.
    #[serde(default)]
    pub depth: f32,
    /// Rivière : niveau de l'eau tous les [`RIVER_LEVEL_STEP`] mètres le long de la courbe
    /// (calculé au creusement, sert au maillage de l'eau).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub water_levels: Vec<f32>,
    /// Lit calculé d'une rivière née du relief : débit, niveaux et histoire en chaque point.
    /// Sans lui, la rivière est un simple tracé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed: Option<RiverBed>,
}

/// Longueur maximale d'une route ou d'une rivière (m) : un peu plus que le plus grand terrain.
const MAX_LENGTH: f32 = 300_000.0;

/// Refuse un tracé qui passe par un point infini ou plus long que `max` : il est parcouru pas à
/// pas et remplirait la mémoire.
pub(crate) fn check_length(
    what: &str,
    points: impl Iterator<Item = Vec3>,
    max: f32,
) -> Result<(), TerrainError> {
    let mut length = 0.0;
    let mut last: Option<Vec3> = None;
    for point in points {
        if !point.is_finite() {
            return Err(TerrainError::Invalid(format!(
                "{what} : point {point} invalide"
            )));
        }
        length += last.map_or(0.0, |p| p.distance(point));
        last = Some(point);
    }
    if length <= max {
        Ok(())
    } else {
        Err(TerrainError::Invalid(format!(
            "{what} de {length:.0} m : {max:.0} m au plus"
        )))
    }
}

/// Point d'une courbe Catmull-Rom uniforme entre `p1` et `p2` (`t` de 0 à 1).
#[must_use]
pub fn catmull_rom(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> Vec2 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

/// Échantillonne la courbe passant par `points` tous les `step` mètres environ.
#[must_use]
pub fn sample_curve(points: &[Vec2], step: f32) -> Vec<Vec2> {
    match points.len() {
        0 => return Vec::new(),
        1 => return points.to_vec(),
        _ => {}
    }
    let step = step.max(0.05);
    let n = points.len();
    let at = |k: isize| points[k.clamp(0, n as isize - 1) as usize];
    let mut out = vec![points[0]];
    for k in 0..n - 1 {
        let (p0, p1, p2, p3) = (
            at(k as isize - 1),
            at(k as isize),
            at(k as isize + 1),
            at(k as isize + 2),
        );
        let segs = ((p1.distance(p2) / step).ceil() as usize).max(1);
        for s in 1..=segs {
            out.push(catmull_rom(p0, p1, p2, p3, s as f32 / segs as f32));
        }
    }
    out
}

/// Longueurs cumulées le long d'une polyligne.
#[must_use]
pub fn cumulative_lengths(line: &[Vec2]) -> Vec<f32> {
    let mut acc = 0.0;
    let mut out = Vec::with_capacity(line.len());
    for (k, p) in line.iter().enumerate() {
        if k > 0 {
            acc += p.distance(line[k - 1]);
        }
        out.push(acc);
    }
    out
}

/// Moyenne glissante de `values` sur ± `radius` éléments.
fn moving_average(values: &[f32], radius: usize) -> Vec<f32> {
    let n = values.len();
    let mut prefix = vec![0.0f64; n + 1];
    for (k, v) in values.iter().enumerate() {
        prefix[k + 1] = prefix[k] + f64::from(*v);
    }
    (0..n)
        .map(|k| {
            let a = k.saturating_sub(radius);
            let b = (k + radius + 1).min(n);
            ((prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect()
}

/// Pour chaque échantillon proche de la courbe : distance minimale et indice du point de la
/// polyligne le plus proche. Les autres restent à `f32::INFINITY`.
pub(crate) fn stamp_distances(map: &Heightmap, line: &[Vec2], reach: f32) -> (Vec<f32>, Vec<u32>) {
    let mut dist = vec![f32::INFINITY; map.cols() * map.rows()];
    let mut nearest = vec![0u32; map.cols() * map.rows()];
    for k in 0..line.len() {
        let a = line[k];
        let b = line.get(k + 1).copied().unwrap_or(a);
        let mid = (a + b) * 0.5;
        let Some((i0, j0, i1, j1)) = map.sample_rect(mid.x, mid.y, reach + a.distance(b) * 0.5)
        else {
            continue;
        };
        let ab = b - a;
        let len2 = ab.length_squared();
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = map.sample_pos(i, j);
                let t = if len2 > 0.0 {
                    ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d = p.distance(a + ab * t);
                let idx = j * map.cols() + i;
                if d < dist[idx] {
                    dist[idx] = d;
                    nearest[idx] = if t > 0.5 {
                        (k + 1).min(line.len() - 1)
                    } else {
                        k
                    } as u32;
                }
            }
        }
    }
    (dist, nearest)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl TerrainSpline {
    /// Vérifie points et largeur.
    ///
    /// # Errors
    /// Moins de 2 points, largeur ou profondeur invalide.
    pub fn validate(&self) -> Result<(), TerrainError> {
        if self.points.len() < 2 {
            return Err(TerrainError::Invalid(format!(
                "spline : {} point(s), au moins 2 attendus ([[x, z], …] en mètres)",
                self.points.len()
            )));
        }
        if !(self.width.is_finite() && self.width > 0.5 && self.width <= 500.0) {
            return Err(TerrainError::Invalid(format!(
                "largeur {} m invalide (de 0,5 à 500 m)",
                self.width
            )));
        }
        if self.kind == SplineKind::River
            && !(self.depth.is_finite() && (0.2..=100.0).contains(&self.depth))
        {
            return Err(TerrainError::Invalid(format!(
                "profondeur de rivière {} m invalide (de 0,2 à 100 m)",
                self.depth
            )));
        }
        if let Some(bed) = &self.bed {
            bed.validate(self.points.len())?;
        }
        let points = self.points.iter().map(|[x, z]| Vec3::new(*x, 0.0, *z));
        check_length("spline", points, MAX_LENGTH)
    }

    /// Courbe échantillonnée tous les `step` mètres.
    #[must_use]
    pub fn curve(&self, step: f32) -> Vec<Vec2> {
        let pts: Vec<Vec2> = self.points.iter().map(|p| Vec2::from(*p)).collect();
        sample_curve(&pts, step)
    }

    /// Niveau de l'eau à l'abscisse `s` (m) le long de la rivière.
    #[must_use]
    pub fn water_level_at(&self, s: f32) -> Option<f32> {
        let n = self.water_levels.len();
        if n == 0 {
            return None;
        }
        let g = (s / RIVER_LEVEL_STEP).clamp(0.0, (n - 1) as f32);
        let k = g.floor() as usize;
        let f = g - k as f32;
        let a = self.water_levels[k];
        let b = self.water_levels[(k + 1).min(n - 1)];
        Some(a + (b - a) * f)
    }

    /// Distance horizontale de (x, z) à la courbe.
    #[must_use]
    pub fn distance_to(&self, p: Vec2) -> f32 {
        let line = self.curve(2.0);
        line.windows(2)
            .map(|w| {
                let ab = w[1] - w[0];
                let len2 = ab.length_squared();
                let t = if len2 > 0.0 {
                    ((p - w[0]).dot(ab) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                p.distance(w[0] + ab * t)
            })
            .fold(f32::INFINITY, f32::min)
    }

    /// Peint la spline : couche `road` sur la route, `sand` dans le lit et sur les berges.
    ///
    /// # Errors
    /// Couche `road` ou `sand` absente.
    pub fn paint(&self, map: &Heightmap, layers: &mut Layers) -> Result<(), TerrainError> {
        if let Some(bed) = &self.bed {
            return self.paint_bed(bed, map, layers);
        }
        let half = self.width * 0.5;
        let (layer, reach, edge) = match self.kind {
            SplineKind::Road => (layers.index("road")?, half + 1.5, half - 1.0),
            SplineKind::River => (layers.index("sand")?, half + 5.0, half + 2.0),
        };
        let line = self.curve(map.spacing().min(self.width * 0.5).max(0.5));
        let (dist, _) = stamp_distances(map, &line, reach);
        let cols = map.cols();
        let mut w = vec![0.0; layers.defs().len()];
        for (idx, d) in dist.iter().enumerate() {
            if *d > reach {
                continue;
            }
            let a = 1.0 - smoothstep(edge, reach, *d);
            let (i, j) = (idx % cols, idx / cols);
            for (q, slot) in w.iter_mut().enumerate() {
                let cur = f32::from(layers.weight(i, j, q)) / 255.0;
                *slot = if q == layer {
                    cur + (1.0 - cur) * a
                } else {
                    cur * (1.0 - a)
                };
            }
            layers.set_sample(i, j, &w);
        }
        Ok(())
    }

    /// Le lit d'une rivière née du relief : blocs dans les torrents, galets puis sable vers
    /// l'aval, terre nue sur la berge.
    fn paint_bed(
        &self,
        bed: &RiverBed,
        map: &Heightmap,
        layers: &mut Layers,
    ) -> Result<(), TerrainError> {
        let line: Vec<Vec2> = self.points.iter().map(|p| Vec2::from(*p)).collect();
        let (rock, sand, dirt) = (
            layers.index("rock")?,
            layers.index("sand")?,
            layers.index("dirt")?,
        );
        let gravel = layers.ensure("gravel", GRAVEL)?;
        let half = |k: usize| bed.half_width(k).max(map.spacing() * 0.6);
        let widest = (0..line.len()).map(half).fold(0.0f32, f32::max);
        let bank = map.spacing().max(1.0) * 1.2;
        let matter: Vec<usize> = (0..line.len())
            .map(|k| {
                let (a, b) = (k.saturating_sub(8), (k + 8).min(line.len() - 1));
                let far: f32 = line[a..=b].windows(2).map(|w| w[0].distance(w[1])).sum();
                let slope = (bed.levels[a] - bed.levels[b]).max(0.0) / far.max(1.0);
                let size = regime::pebble(bed.flows[k], slope);
                match bed.role {
                    Role::Oxbow => dirt,
                    _ if size > 0.2 => rock,
                    _ if size > 0.004 => gravel,
                    _ => sand,
                }
            })
            .collect();
        let (dist, near) = stamp_distances(map, &line, widest + bank);
        let cols = map.cols();
        let mut w = vec![0.0; layers.defs().len()];
        for (idx, d) in dist.iter().enumerate() {
            let k = near[idx] as usize;
            if *d > half(k) + bank {
                continue;
            }
            let (layer, share) = if *d <= half(k) {
                (matter[k], 1.0)
            } else {
                (dirt, 0.8 * (1.0 - (d - half(k)) / bank))
            };
            let (i, j) = (idx % cols, idx / cols);
            for (q, slot) in w.iter_mut().enumerate() {
                let cur = f32::from(layers.weight(i, j, q)) / 255.0;
                *slot = cur * (1.0 - share) + if q == layer { share } else { 0.0 };
            }
            layers.set_sample(i, j, &w);
        }
        Ok(())
    }

    /// Applique la spline au terrain (aplatir/peindre ou creuser). Pour une rivière, calcule
    /// et enregistre `water_levels`. Renvoie le nombre d'échantillons modifiés.
    ///
    /// # Errors
    /// Spline invalide.
    pub fn apply(
        &mut self,
        map: &mut Heightmap,
        layers: Option<&mut Layers>,
        water_level: f32,
    ) -> Result<usize, TerrainError> {
        self.validate()?;
        let step = map.spacing().min(self.width * 0.5).max(0.5);
        let line = self.curve(step);
        let raw: Vec<f32> = line.iter().map(|p| map.height_at(p.x, p.y)).collect();
        let window = ((40.0 + self.width * 2.0) / step) as usize;
        let mut profile = moving_average(&raw, window.max(1));
        let half = self.width * 0.5;
        let lengths = cumulative_lengths(&line);
        match self.kind {
            SplineKind::Road => {
                // Pente longitudinale limitée à 10 % (aller-retour).
                let max_grade = 0.10 * step;
                for k in 1..profile.len() {
                    profile[k] =
                        profile[k].clamp(profile[k - 1] - max_grade, profile[k - 1] + max_grade);
                }
                for k in (0..profile.len().saturating_sub(1)).rev() {
                    profile[k] =
                        profile[k].clamp(profile[k + 1] - max_grade, profile[k + 1] + max_grade);
                }
                let shoulder = self.width.max(6.0) * 1.5;
                let (dist, nearest) = stamp_distances(map, &line, half + shoulder);
                let mut changed = 0;
                let cols = map.cols();
                for (idx, d) in dist.iter().enumerate() {
                    if !d.is_finite() || *d > half + shoulder {
                        continue;
                    }
                    let target = profile[nearest[idx] as usize];
                    let blend = 1.0 - smoothstep(half, half + shoulder, *d);
                    let (i, j) = (idx % cols, idx / cols);
                    let h = map.get(i as isize, j as isize);
                    map.set(i, j, h + (target - h) * blend);
                    changed += 1;
                }
                if let Some(layers) = layers {
                    self.paint(map, layers)?;
                }
                Ok(changed)
            }
            SplineKind::River => {
                // Niveau de l'eau : terrain lissé moins une berge, jamais plus haut qu'en amont,
                // jamais sous le niveau général de l'eau.
                let bank = (self.depth * 0.5).max(0.5);
                let mut level = f32::INFINITY;
                for v in &mut profile {
                    level = level.min(*v - bank);
                    *v = level.max(water_level + 0.3);
                }
                let total = lengths.last().copied().unwrap_or(0.0);
                let count = (total / RIVER_LEVEL_STEP).ceil() as usize + 1;
                let mut k = 0;
                self.water_levels = (0..count)
                    .map(|n| {
                        let s = n as f32 * RIVER_LEVEL_STEP;
                        while k + 1 < lengths.len() && lengths[k + 1] < s {
                            k += 1;
                        }
                        profile[k]
                    })
                    .collect();
                let bank_width = self.depth * 3.0 + half;
                let (dist, nearest) = stamp_distances(map, &line, half + bank_width);
                let cols = map.cols();
                let mut changed = 0;
                for (idx, d) in dist.iter().enumerate() {
                    if !d.is_finite() || *d > half + bank_width {
                        continue;
                    }
                    let lvl = profile[nearest[idx] as usize];
                    let target = if *d <= half {
                        lvl - self.depth * (1.0 - (d / half).powi(2) * 0.7)
                    } else {
                        // Berge : remonte doucement de 0,3 × profondeur au bord du lit.
                        let u = (d - half) / bank_width;
                        lvl - self.depth * 0.3 + (self.depth * 0.3 + bank * 2.0 + 30.0 * u * u) * u
                    };
                    let (i, j) = (idx % cols, idx / cols);
                    let h = map.get(i as isize, j as isize);
                    if target < h {
                        map.set(i, j, target);
                        changed += 1;
                    }
                }
                if let Some(layers) = layers {
                    self.paint(map, layers)?;
                }
                Ok(changed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layers::default_layers;

    #[test]
    fn catmull_rom_passes_through_points() {
        let pts = [Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(20.0, 10.0)];
        let c = sample_curve(&pts, 1.0);
        assert_eq!(c[0], pts[0]);
        assert!(c.iter().any(|p| p.distance(pts[1]) < 1e-4));
        assert!(c.last().unwrap().distance(pts[2]) < 1e-4);
        let l = cumulative_lengths(&c);
        assert!(*l.last().unwrap() > 24.0);
    }

    fn bumpy() -> Heightmap {
        let mut m = Heightmap::flat(Vec2::splat(400.0), 2.0, Vec2::ZERO, 20.0).unwrap();
        for j in 0..m.rows() {
            for i in 0..m.cols() {
                let p = m.sample_pos(i, j);
                m.set(
                    i,
                    j,
                    20.0 + (p.x * 0.05).sin() * 6.0 + (p.y * 0.03).cos() * 4.0,
                );
            }
        }
        m
    }

    #[test]
    fn road_flattens_and_paints() {
        let mut m = bumpy();
        let mut layers = Layers::new(default_layers(), m.cols(), m.rows()).unwrap();
        let mut road = TerrainSpline {
            kind: SplineKind::Road,
            points: vec![[10.0, 200.0], [200.0, 180.0], [390.0, 200.0]],
            width: 8.0,
            depth: 0.0,
            water_levels: Vec::new(),
            bed: None,
        };
        assert!(road.apply(&mut m, Some(&mut layers), 0.0).unwrap() > 1000);
        // En travers : plat (moins de 0,3 m sur la largeur).
        for x in [60.0, 200.0, 330.0] {
            let c = road.curve(1.0);
            let p = c
                .iter()
                .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
                .unwrap();
            let a = m.height_at(p.x, p.y - 3.0);
            let b = m.height_at(p.x, p.y + 3.0);
            assert!((a - b).abs() < 0.6, "x={x} {a} {b}");
            assert_eq!(layers.dominant_at(&m, p.x, p.y), "road");
        }
    }

    #[test]
    fn river_carves_a_bed_below_its_water() {
        let mut m = bumpy();
        let mut river = TerrainSpline {
            kind: SplineKind::River,
            points: vec![[200.0, 0.0], [210.0, 200.0], [200.0, 400.0]],
            width: 12.0,
            depth: 2.0,
            water_levels: Vec::new(),
            bed: None,
        };
        river.apply(&mut m, None, 0.0).unwrap();
        assert!(river.water_levels.len() > 30);
        assert!(
            river.water_levels.windows(2).all(|w| w[1] <= w[0] + 1e-4),
            "jamais en montée"
        );
        let lvl = river.water_level_at(200.0).unwrap();
        assert!(m.height_at(210.0, 200.0) < lvl - 1.0);
        assert!(river.distance_to(Vec2::new(210.0, 200.0)) < 1.0);
        let bad = TerrainSpline {
            points: vec![[0.0, 0.0]],
            ..river
        };
        assert!(
            bad.validate()
                .unwrap_err()
                .to_string()
                .contains("au moins 2")
        );
    }
}
