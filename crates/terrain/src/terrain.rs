//! Le terrain complet : hauteurs, couches, trous, routes, rivières, grottes, et l'API
//! utilisée par les autres systèmes (streaming, navigation, végétation, creuser).

use glam::{Vec2, Vec3};
use serde::Serialize;

use crate::brush::{Brush, Falloff};
use crate::layers::PaintRules;
use crate::spline::{SplineKind, TerrainSpline, cumulative_lengths};
use crate::{Cave, Heightmap, Layers, TerrainError, TerrainRecipe};

/// Coordonnées d'un morceau (chunk) de terrain : (0, 0) = coin nord-ouest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct ChunkCoord {
    /// Colonne (vers l'est).
    pub x: u32,
    /// Ligne (vers le sud).
    pub z: u32,
}

/// Ce qu'il y a à la verticale d'un point (x, z).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SurfaceSample {
    /// Hauteur du sol (m).
    pub height: f32,
    /// Normale de la surface.
    pub normal: [f32; 3],
    /// Pente en degrés.
    pub slope: f32,
    /// Couche de texture dominante.
    pub layer: String,
    /// Surface de l'eau au-dessus du sol (lac, mer, rivière), s'il y en a.
    pub water_surface: Option<f32>,
    /// Trou dans le maillage (entrée de grotte).
    pub hole: bool,
    /// Sol et plafond d'un tunnel de grotte à cette verticale.
    pub cave: Option<[f32; 2]>,
    /// `false` hors des limites du terrain (valeurs du bord le plus proche).
    pub inside: bool,
}

/// Terrain chargé en mémoire.
#[derive(Debug, Clone, PartialEq)]
pub struct Terrain {
    /// Nom.
    pub name: String,
    /// Hauteurs.
    pub heights: Heightmap,
    /// Poids des couches de texture.
    pub layers: Layers,
    /// Trous du maillage (entrées de grottes), un booléen par échantillon.
    pub holes: Vec<bool>,
    /// Niveau de l'eau (lacs, mer).
    pub water_level: f32,
    /// Règles de peinture automatique.
    pub rules: PaintRules,
    /// Routes et rivières.
    pub splines: Vec<TerrainSpline>,
    /// Grottes.
    pub caves: Vec<Cave>,
    /// Recette d'origine (si le terrain a été généré).
    pub recipe: Option<TerrainRecipe>,
    /// Compteur de modifications (incrémenté à chaque sauvegarde).
    pub revision: u64,
}

impl Terrain {
    /// Terrain plat de `size` mètres à `spacing` m par échantillon, centré sur l'origine.
    ///
    /// # Errors
    /// Taille ou résolution invalide.
    pub fn flat(name: &str, size: Vec2, spacing: f32, height: f32) -> Result<Self, TerrainError> {
        let heights = Heightmap::flat(size, spacing, -size * 0.5, height)?;
        let (c, r) = (heights.cols(), heights.rows());
        Ok(Self {
            name: name.to_owned(),
            layers: Layers::new(crate::layers::default_layers(), c, r)?,
            holes: vec![false; c * r],
            heights,
            water_level: 0.0,
            rules: PaintRules::default(),
            splines: Vec::new(),
            caves: Vec::new(),
            recipe: None,
            revision: 0,
        })
    }

    /// Hauteur du sol (surface du heightmap) en (x, z), interpolée.
    #[must_use]
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.heights.height_at(x, z)
    }

    /// Normale de la surface en (x, z).
    #[must_use]
    pub fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        self.heights.normal_at(x, z)
    }

    /// Pente en degrés en (x, z).
    #[must_use]
    pub fn slope_at(&self, x: f32, z: f32) -> f32 {
        self.heights.slope_at(x, z)
    }

    /// `true` si le point 3D est dans le vide d'une grotte.
    #[must_use]
    pub fn is_cave(&self, x: f32, y: f32, z: f32) -> bool {
        let p = Vec3::new(x, y, z);
        self.caves.iter().any(|c| c.contains(p))
    }

    /// Sol et plafond de la grotte à la verticale de (x, z) (la plus basse s'il y en a
    /// plusieurs).
    #[must_use]
    pub fn cave_at(&self, x: f32, z: f32) -> Option<(f32, f32)> {
        self.caves
            .iter()
            .filter_map(|c| c.floor_ceiling_at(x, z))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Hauteur du sol sous un point 3D : sol de la grotte si le point y est, sinon surface.
    #[must_use]
    pub fn ground_below(&self, x: f32, y: f32, z: f32) -> f32 {
        match self.cave_at(x, z) {
            Some((floor, ceiling)) if y >= floor - 0.5 && y <= ceiling => floor,
            _ => self.height_at(x, z),
        }
    }

    /// `true` si (x, z) est dans un trou du maillage (entrée de grotte).
    #[must_use]
    pub fn is_hole(&self, x: f32, z: f32) -> bool {
        let g = self.heights.grid_coords(x, z);
        if !self.heights.contains(x, z) {
            return false;
        }
        let (i, j) = (g.x.round() as usize, g.y.round() as usize);
        self.holes
            .get(j * self.heights.cols() + i)
            .copied()
            .unwrap_or(false)
    }

    /// Surface de l'eau en (x, z) si le sol y est sous l'eau (lac, mer) ou dans une rivière.
    #[must_use]
    pub fn water_surface_at(&self, x: f32, z: f32) -> Option<f32> {
        let ground = self.height_at(x, z);
        let mut surface = (ground < self.water_level).then_some(self.water_level);
        let p = Vec2::new(x, z);
        for s in self.splines.iter().filter(|s| s.kind == SplineKind::River) {
            if s.distance_to(p) > s.width * 0.5 + 1.0 {
                continue;
            }
            let line = s.curve(2.0);
            let lengths = cumulative_lengths(&line);
            let k = line
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p)))
                .map_or(0, |(k, _)| k);
            if let Some(level) = s.water_level_at(lengths[k])
                && level > ground
            {
                surface = Some(surface.map_or(level, |w: f32| w.max(level)));
            }
        }
        surface
    }

    /// Tout ce que l'on sait de la verticale (x, z).
    #[must_use]
    pub fn sample(&self, x: f32, z: f32) -> SurfaceSample {
        SurfaceSample {
            height: self.height_at(x, z),
            normal: self.normal_at(x, z).to_array(),
            slope: self.slope_at(x, z),
            layer: self.layers.dominant_at(&self.heights, x, z).to_owned(),
            water_surface: self.water_surface_at(x, z),
            hole: self.is_hole(x, z),
            cave: self.cave_at(x, z).map(|(a, b)| [a, b]),
            inside: self.heights.contains(x, z),
        }
    }

    /// Sculpte avec un pinceau en (x, z). Renvoie le nombre d'échantillons modifiés.
    ///
    /// # Errors
    /// Pinceau invalide.
    pub fn sculpt(&mut self, brush: &Brush, x: f32, z: f32) -> Result<usize, TerrainError> {
        brush.apply(&mut self.heights, x, z)
    }

    /// Peint la couche `layer` dans un disque.
    ///
    /// # Errors
    /// Couche inconnue, rayon ou force invalides.
    pub fn paint(
        &mut self,
        layer: &str,
        x: f32,
        z: f32,
        radius: f32,
        strength: f32,
        falloff: Falloff,
    ) -> Result<usize, TerrainError> {
        self.layers.paint(
            &self.heights,
            layer,
            Vec2::new(x, z),
            radius,
            strength,
            falloff,
        )
    }

    /// Repeint tout le terrain selon les règles (pente, altitude), puis les routes et
    /// rivières par-dessus.
    pub fn auto_paint(&mut self) {
        let seed = self.recipe.as_ref().map_or(1, |r| r.seed);
        self.layers
            .auto_paint(&self.heights, &self.rules, self.water_level, seed);
        for s in &self.splines {
            // Les couches par défaut existent toujours après une génération ; sinon on ignore.
            let _ = s.paint(&self.heights, &mut self.layers);
        }
    }

    /// Ajoute une route ou une rivière (appliquée aussitôt au terrain).
    ///
    /// # Errors
    /// Spline invalide ou couche `road` / `sand` absente.
    pub fn add_spline(&mut self, mut spline: TerrainSpline) -> Result<usize, TerrainError> {
        let changed = spline.apply(&mut self.heights, Some(&mut self.layers), self.water_level)?;
        self.splines.push(spline);
        Ok(changed)
    }

    /// Ajoute une grotte et perce l'entrée dans le maillage. Renvoie le nombre
    /// d'échantillons percés.
    ///
    /// # Errors
    /// Grotte invalide.
    pub fn add_cave(&mut self, cave: Cave) -> Result<usize, TerrainError> {
        cave.validate()?;
        let n = cave.punch_holes(&self.heights, &mut self.holes);
        self.caves.push(cave);
        Ok(n)
    }

    /// Creuse un trou de `depth` mètres au centre, rayon `radius`, en (x, z), et peint la
    /// terre. Renvoie les morceaux (de `chunk_size` m) à recuire. Utilisé par « creuser ».
    ///
    /// # Errors
    /// Rayon ou profondeur invalides.
    pub fn apply_dig(
        &mut self,
        x: f32,
        z: f32,
        radius: f32,
        depth: f32,
        chunk_size: f32,
    ) -> Result<Vec<ChunkCoord>, TerrainError> {
        if !(depth.is_finite() && depth > 0.0) {
            return Err(TerrainError::Invalid(format!(
                "profondeur {depth} m invalide (> 0 attendu)"
            )));
        }
        let brush = Brush {
            kind: crate::BrushKind::Lower,
            radius,
            strength: depth,
            falloff: Falloff::Smooth,
        };
        brush.apply(&mut self.heights, x, z)?;
        // Couches libres : si « dirt » n'existe pas, seule la forme change.
        let _ = self.paint("dirt", x, z, radius, 1.0, Falloff::Smooth);
        Ok(self.chunks_in_radius(x, z, radius, chunk_size))
    }

    /// Nombre de morceaux (x, z) pour une taille de morceau de `chunk_size` mètres.
    #[must_use]
    pub fn chunk_grid(&self, chunk_size: f32) -> (u32, u32) {
        let size = self.heights.size();
        let cs = chunk_size.max(self.heights.spacing());
        (
            ((size.x / cs).ceil() as u32).max(1),
            ((size.y / cs).ceil() as u32).max(1),
        )
    }

    /// Rectangle (min, max) en (x, z) d'un morceau.
    #[must_use]
    pub fn chunk_rect(&self, coord: ChunkCoord, chunk_size: f32) -> (Vec2, Vec2) {
        let o = self.heights.origin();
        let size = self.heights.size();
        let min = o + Vec2::new(coord.x as f32, coord.z as f32) * chunk_size;
        let max = (min + Vec2::splat(chunk_size)).min(o + size);
        (min, max)
    }

    /// Morceau contenant (x, z), s'il est sur le terrain.
    #[must_use]
    pub fn chunk_at(&self, x: f32, z: f32, chunk_size: f32) -> Option<ChunkCoord> {
        if !self.heights.contains(x, z) {
            return None;
        }
        let (nx, nz) = self.chunk_grid(chunk_size);
        let g = (Vec2::new(x, z) - self.heights.origin()) / chunk_size;
        Some(ChunkCoord {
            x: (g.x as u32).min(nx - 1),
            z: (g.y as u32).min(nz - 1),
        })
    }

    /// Morceaux touchés par un disque.
    #[must_use]
    pub fn chunks_in_radius(
        &self,
        x: f32,
        z: f32,
        radius: f32,
        chunk_size: f32,
    ) -> Vec<ChunkCoord> {
        let (nx, nz) = self.chunk_grid(chunk_size);
        let mut out = Vec::new();
        for cz in 0..nz {
            for cx in 0..nx {
                let c = ChunkCoord { x: cx, z: cz };
                let (lo, hi) = self.chunk_rect(c, chunk_size);
                let q = Vec2::new(x, z).clamp(lo, hi);
                if q.distance(Vec2::new(x, z)) <= radius {
                    out.push(c);
                }
            }
        }
        out
    }

    /// Résumé lisible (outil `terrain_info`).
    #[must_use]
    pub fn summary(&self) -> serde_json::Value {
        let (lo, hi) = self.heights.min_max();
        let size = self.heights.size();
        let o = self.heights.origin();
        let below = self
            .heights
            .data()
            .iter()
            .filter(|h| **h < self.water_level)
            .count() as f32
            / self.heights.data().len() as f32;
        serde_json::json!({
            "name": self.name,
            "size_m": [size.x, size.y],
            "area_km2": size.x * size.y / 1.0e6,
            "resolution_m": self.heights.spacing(),
            "samples": [self.heights.cols(), self.heights.rows()],
            "bounds": { "min": [o.x, o.y], "max": [o.x + size.x, o.y + size.y] },
            "height_min": lo,
            "height_max": hi,
            "water_level": self.water_level,
            "underwater_fraction": below,
            "snow_line": self.rules.snow_line,
            "layers": self.layers.defs().iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            "roads": self.splines.iter().filter(|s| s.kind == SplineKind::Road).count(),
            "rivers": self.splines.iter().filter(|s| s.kind == SplineKind::River).count(),
            "caves": self.caves.iter().map(|c| serde_json::json!({
                "entrance": c.points.first(), "end": c.points.last(), "points": c.points, "radius": c.radius
            })).collect::<Vec<_>>(),
            "holes": self.holes.iter().filter(|h| **h).count(),
            "revision": self.revision,
            "axes": "x = est, z = sud (nord = -z), y = haut ; 1 unité = 1 m ; terrain centré sur l'origine",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dig_lowers_and_reports_chunks() {
        let mut t = Terrain::flat("t", Vec2::splat(512.0), 2.0, 10.0).unwrap();
        assert_eq!(t.chunk_grid(256.0), (2, 2));
        let chunks = t.apply_dig(0.0, 0.0, 4.0, 2.0, 256.0).unwrap();
        assert_eq!(chunks.len(), 4, "le centre touche les 4 morceaux");
        assert!((t.height_at(0.0, 0.0) - 8.0).abs() < 1e-3);
        assert_eq!(t.sample(0.0, 0.0).layer, "dirt");
        assert_eq!(
            t.chunk_at(-200.0, 200.0, 256.0),
            Some(ChunkCoord { x: 0, z: 1 })
        );
        assert_eq!(t.chunk_at(-300.0, 0.0, 256.0), None);
        assert!(t.apply_dig(0.0, 0.0, 4.0, -1.0, 256.0).is_err());
    }
}
