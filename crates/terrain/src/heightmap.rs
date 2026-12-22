//! Grille de hauteurs régulière dans le plan XZ (Y vers le haut, 1 unité = 1 m).

use glam::{Vec2, Vec3};

use crate::TerrainError;

/// Grille de hauteurs : `cols × rows` échantillons espacés de `spacing` mètres, à partir de
/// `origin` (coin nord-ouest, x et z minimaux).
#[derive(Debug, Clone, PartialEq)]
pub struct Heightmap {
    cols: usize,
    rows: usize,
    spacing: f32,
    origin: Vec2,
    data: Vec<f32>,
}

/// Plus grande grille acceptée (4097 × 4097 ≈ 8 km à 2 m).
pub const MAX_SAMPLES_PER_SIDE: usize = 4097;

fn check_spacing(spacing: f32) -> Result<(), TerrainError> {
    if (0.25..=64.0).contains(&spacing) {
        Ok(())
    } else {
        Err(TerrainError::Invalid(format!(
            "résolution {spacing} m invalide : de 0,25 à 64 m par échantillon"
        )))
    }
}

impl Heightmap {
    /// Grille plate de `size` mètres (x, z) à `spacing` mètres par échantillon, centrée sur
    /// `origin + size / 2`.
    ///
    /// # Errors
    /// Taille ou résolution invalide (message avec les bornes acceptées).
    pub fn flat(size: Vec2, spacing: f32, origin: Vec2, height: f32) -> Result<Self, TerrainError> {
        check_spacing(spacing)?;
        if !(size.x.is_finite() && size.y.is_finite() && size.x >= spacing && size.y >= spacing) {
            return Err(TerrainError::Invalid(format!(
                "taille {}×{} m invalide : au moins une résolution ({spacing} m) par côté",
                size.x, size.y
            )));
        }
        let cols = (size.x / spacing).round() as usize + 1;
        let rows = (size.y / spacing).round() as usize + 1;
        if cols > MAX_SAMPLES_PER_SIDE || rows > MAX_SAMPLES_PER_SIDE {
            return Err(TerrainError::Invalid(format!(
                "terrain trop grand : {cols}×{rows} échantillons (maximum {MAX_SAMPLES_PER_SIDE} par côté) ; augmentez la résolution (m par échantillon) ou découpez en plusieurs terrains"
            )));
        }
        Ok(Self {
            cols,
            rows,
            spacing,
            origin,
            data: vec![height; cols * rows],
        })
    }

    /// Grille à partir de données existantes (ligne par ligne, z croissant).
    ///
    /// # Errors
    /// Nombre de valeurs différent de `cols × rows`, résolution ou position invalide.
    pub fn from_data(
        cols: usize,
        rows: usize,
        spacing: f32,
        origin: Vec2,
        data: Vec<f32>,
    ) -> Result<Self, TerrainError> {
        check_spacing(spacing)?;
        if !origin.is_finite() || data.iter().any(|h| !h.is_finite()) {
            return Err(TerrainError::Invalid(format!(
                "terrain à l'origine {origin} : position et hauteurs doivent être des nombres finis"
            )));
        }
        if cols > MAX_SAMPLES_PER_SIDE || rows > MAX_SAMPLES_PER_SIDE {
            return Err(TerrainError::Invalid(format!(
                "grille {cols}×{rows} : {MAX_SAMPLES_PER_SIDE} échantillons par côté au plus"
            )));
        }
        if data.len() != cols * rows || cols < 2 || rows < 2 {
            return Err(TerrainError::Invalid(format!(
                "grille {cols}×{rows} : {} valeurs reçues, {} attendues (au moins 2×2)",
                data.len(),
                cols * rows
            )));
        }
        Ok(Self {
            cols,
            rows,
            spacing,
            origin,
            data,
        })
    }

    /// Nombre d'échantillons en x.
    #[must_use]
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Nombre d'échantillons en z.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Mètres entre deux échantillons.
    #[must_use]
    pub fn spacing(&self) -> f32 {
        self.spacing
    }

    /// Coin (x, z) minimal.
    #[must_use]
    pub fn origin(&self) -> Vec2 {
        self.origin
    }

    /// Taille couverte (x, z) en mètres.
    #[must_use]
    pub fn size(&self) -> Vec2 {
        Vec2::new(
            (self.cols - 1) as f32 * self.spacing,
            (self.rows - 1) as f32 * self.spacing,
        )
    }

    /// Valeurs brutes (ligne par ligne).
    #[must_use]
    pub fn data(&self) -> &[f32] {
        &self.data
    }

    /// Valeurs brutes modifiables.
    pub fn data_mut(&mut self) -> &mut [f32] {
        &mut self.data
    }

    /// Hauteur de l'échantillon (i, j), indices bornés à la grille.
    #[must_use]
    pub fn get(&self, i: isize, j: isize) -> f32 {
        let i = i.clamp(0, self.cols as isize - 1) as usize;
        let j = j.clamp(0, self.rows as isize - 1) as usize;
        self.data[j * self.cols + i]
    }

    /// Modifie l'échantillon (i, j) s'il existe.
    pub fn set(&mut self, i: usize, j: usize, h: f32) {
        if i < self.cols && j < self.rows {
            self.data[j * self.cols + i] = h;
        }
    }

    /// Position monde (x, z) de l'échantillon (i, j).
    #[must_use]
    pub fn sample_pos(&self, i: usize, j: usize) -> Vec2 {
        self.origin + Vec2::new(i as f32, j as f32) * self.spacing
    }

    /// Coordonnées de grille (fractionnaires) du point monde (x, z).
    #[must_use]
    pub fn grid_coords(&self, x: f32, z: f32) -> Vec2 {
        (Vec2::new(x, z) - self.origin) / self.spacing
    }

    /// `true` si (x, z) est sur le terrain.
    #[must_use]
    pub fn contains(&self, x: f32, z: f32) -> bool {
        let g = self.grid_coords(x, z);
        g.x >= 0.0 && g.y >= 0.0 && g.x <= (self.cols - 1) as f32 && g.y <= (self.rows - 1) as f32
    }

    /// Hauteur interpolée (bilinéaire) en (x, z) ; hors du terrain : bord le plus proche.
    #[must_use]
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let g = self.grid_coords(x, z);
        let gx = g.x.clamp(0.0, (self.cols - 1) as f32);
        let gz = g.y.clamp(0.0, (self.rows - 1) as f32);
        let (i, j) = (gx.floor() as isize, gz.floor() as isize);
        let (fx, fz) = (gx - i as f32, gz - j as f32);
        let a = self.get(i, j) + (self.get(i + 1, j) - self.get(i, j)) * fx;
        let b = self.get(i, j + 1) + (self.get(i + 1, j + 1) - self.get(i, j + 1)) * fx;
        a + (b - a) * fz
    }

    /// Normale unitaire de la surface en (x, z) (différences centrées).
    #[must_use]
    pub fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        let d = self.spacing;
        let dx = self.height_at(x + d, z) - self.height_at(x - d, z);
        let dz = self.height_at(x, z + d) - self.height_at(x, z - d);
        Vec3::new(-dx, 2.0 * d, -dz).normalize_or(Vec3::Y)
    }

    /// Normale à l'échantillon (i, j) (maillage).
    #[must_use]
    pub fn normal_at_sample(&self, i: usize, j: usize) -> Vec3 {
        let (i, j) = (i as isize, j as isize);
        let dx = self.get(i + 1, j) - self.get(i - 1, j);
        let dz = self.get(i, j + 1) - self.get(i, j - 1);
        Vec3::new(-dx, 2.0 * self.spacing, -dz).normalize_or(Vec3::Y)
    }

    /// Pente en degrés (0 = plat, 90 = vertical) en (x, z).
    #[must_use]
    pub fn slope_at(&self, x: f32, z: f32) -> f32 {
        self.normal_at(x, z).y.clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// Pente en degrés à l'échantillon (i, j).
    #[must_use]
    pub fn slope_at_sample(&self, i: usize, j: usize) -> f32 {
        self.normal_at_sample(i, j)
            .y
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    }

    /// Hauteurs minimale et maximale.
    #[must_use]
    pub fn min_max(&self) -> (f32, f32) {
        self.data
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &h| (lo.min(h), hi.max(h)))
    }

    /// Indices (i0, j0, i1, j1) inclus des échantillons à moins de `radius` de (x, z).
    #[must_use]
    pub fn sample_rect(&self, x: f32, z: f32, radius: f32) -> Option<(usize, usize, usize, usize)> {
        let lo = self.grid_coords(x - radius, z - radius);
        let hi = self.grid_coords(x + radius, z + radius);
        let max_i = (self.cols - 1) as f32;
        let max_j = (self.rows - 1) as f32;
        if hi.x < 0.0 || hi.y < 0.0 || lo.x > max_i || lo.y > max_j {
            return None;
        }
        Some((
            lo.x.ceil().clamp(0.0, max_i) as usize,
            lo.y.ceil().clamp(0.0, max_j) as usize,
            hi.x.floor().clamp(0.0, max_i) as usize,
            hi.y.floor().clamp(0.0, max_j) as usize,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear_sampling_and_slope() {
        let mut h = Heightmap::flat(Vec2::new(10.0, 10.0), 1.0, Vec2::ZERO, 0.0).unwrap();
        assert_eq!((h.cols(), h.rows()), (11, 11));
        // Plan incliné : y = x (45°).
        for j in 0..11 {
            for i in 0..11 {
                h.set(i, j, i as f32);
            }
        }
        assert!((h.height_at(3.25, 7.9) - 3.25).abs() < 1e-5);
        assert!((h.slope_at(5.0, 5.0) - 45.0).abs() < 0.01);
        let n = h.normal_at(5.0, 5.0);
        assert!(n.x < 0.0 && n.y > 0.0 && n.z.abs() < 1e-6);
        // Hors terrain : bord.
        assert!((h.height_at(-5.0, 2.0)).abs() < 1e-6);
        assert!(!h.contains(-0.1, 0.0) && h.contains(10.0, 10.0));
    }

    #[test]
    fn invalid_sizes_are_explained() {
        let err = Heightmap::flat(Vec2::splat(100_000.0), 1.0, Vec2::ZERO, 0.0).unwrap_err();
        assert!(err.to_string().contains("maximum 4097"), "{err}");
        let err = Heightmap::flat(Vec2::splat(100.0), 0.0, Vec2::ZERO, 0.0).unwrap_err();
        assert!(err.to_string().contains("0,25 à 64"), "{err}");
    }
}
