//! Le terrain complet : hauteurs, couches, trous, routes, rivières, grottes, et l'API
//! utilisée par les autres systèmes (streaming, navigation, végétation, creuser).

use glam::{Vec2, Vec3};
use serde::Serialize;

use crate::brush::{Brush, Falloff};
use crate::layers::PaintRules;
use crate::river::net::{Ledger, LiveWater, RiverWish, Rivers, Role};
use crate::rock::blocks::Boulder;
use crate::rock::paint::Paint;
use crate::rock::{Rock, SCREE, Subsoil};
use crate::spline::{SplineKind, TerrainSpline, cumulative_lengths};
use crate::{Cave, Heightmap, Layers, TerrainError, TerrainRecipe, TerrainWear};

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
    /// Blocs tombés des falaises, posés sur le sol.
    pub rocks: Vec<Boulder>,
    /// Recette d'origine (si le terrain a été généré).
    pub recipe: Option<TerrainRecipe>,
    /// Eau calculée en jeu : elle n'est plus dans le maillage du terrain.
    pub live: Option<LiveWater>,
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
            rocks: Vec::new(),
            recipe: None,
            live: None,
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
        let sea = Some(self.water_level);
        [sea, self.bed_water_at(x, z), self.still_water_at(x, z)]
            .into_iter()
            .flatten()
            .filter(|level| *level > ground)
            .reduce(f32::max)
    }

    /// Niveau ordinaire des rivières nées du relief au-dessus de (x, z), même si le sol dépasse.
    #[must_use]
    pub fn bed_water_at(&self, x: f32, z: f32) -> Option<f32> {
        (self.splines.iter())
            .filter_map(|s| s.bed.as_ref()?.water_at(&s.points, Vec2::new(x, z)))
            .reduce(f32::max)
    }

    /// Niveau des rivières tracées à la main au-dessus de (x, z), même si le sol dépasse.
    #[must_use]
    pub fn still_water_at(&self, x: f32, z: f32) -> Option<f32> {
        let mut surface = None;
        let p = Vec2::new(x, z);
        for s in self.splines.iter().filter(|s| s.kind == SplineKind::River) {
            if s.bed.is_some() {
                continue;
            }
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
            if let Some(level) = s.water_level_at(lengths[k]) {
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
        let under = self.under_rocks();
        let changed = brush.apply(&mut self.heights, x, z)?;
        self.carry_rocks(&under);
        Ok(changed)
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
        // Les éboulis viennent d'une chute, pas d'une règle : on les garde.
        let (n, scree) = (self.layers.defs().len(), self.layers.index(SCREE).ok());
        let kept: Option<Vec<u8>> = scree.map(|k| {
            self.layers
                .raw()
                .iter()
                .skip(k)
                .step_by(n)
                .copied()
                .collect()
        });
        self.layers
            .auto_paint(&self.heights, &self.rules, self.water_level, seed);
        if let Some((subsoil, wet)) = self
            .recipe
            .as_ref()
            .and_then(|r| Some((r.rockland()?.subsoil.clone(), r.rock_climate()?.0)))
        {
            self.dress(&subsoil, wet);
        }
        if let Some(kept) = kept {
            let _ = (self.layers).set_share(SCREE, |at| f32::from(kept[at]) / 255.0);
        }
        for s in &self.splines {
            // Les couches par défaut existent toujours après une génération ; sinon on ignore.
            let _ = s.paint(&self.heights, &mut self.layers);
        }
    }

    /// Couleurs et sol nu d'un pays de roche : la terre a la couleur de la pierre dont elle vient,
    /// un pays sec n'a presque pas d'herbe.
    fn dress(&mut self, subsoil: &Subsoil, wet: f32) {
        let stone = Vec3::from(subsoil.main_rock().color());
        let earth = Vec3::new(0.43, 0.33, 0.22);
        self.layers.set_color("rock", stone.to_array());
        self.layers.set_color(SCREE, (stone * 0.93).to_array());
        self.layers
            .set_color("dirt", earth.lerp(stone * 0.9, 1.0 - wet * 0.8).to_array());
        let grass = Vec3::new(0.62, 0.55, 0.32).lerp(Vec3::new(0.30, 0.47, 0.17), wet);
        self.layers.set_color("grass", grass.to_array());
        let all_sand = subsoil.beds.iter().all(|b| b.rock == Rock::Sand);
        if all_sand {
            let sand = Rock::Sand.color();
            self.layers.set_color("sand", sand);
            let _ = self.layers.set_share("sand", |_| 1.0);
        } else if wet < 0.45 {
            // Herbe rase et rare : la terre se voit.
            let _ = self.layers.swap_part("grass", "dirt", 1.0 - wet / 0.45);
        }
    }

    /// Peintre de la roche, si le terrain vient d'un pays de roche.
    #[must_use]
    pub fn rock_paint(&self) -> Option<Paint<'_>> {
        let recipe = self.recipe.as_ref()?;
        let (wet, _) = recipe.rock_climate()?;
        let subsoil = recipe.rockland()?.subsoil;
        Some(Paint::new(
            subsoil,
            wet,
            self.rules.snow_line,
            self.water_level,
            recipe.seed,
        ))
    }

    /// Enlève les blocs tombés sur une route.
    pub(crate) fn clear_roads(&mut self) {
        let (map, layers) = (&self.heights, &self.layers);
        self.rocks
            .retain(|b| layers.dominant_at(map, b.at.x, b.at.z) != "road");
    }

    /// Après un changement du sol : chaque bloc suit le sol sous lui.
    /// (`before` : [`Self::under_rocks`] d'avant le changement).
    fn carry_rocks(&mut self, before: &[f32]) {
        for (b, before) in self.rocks.iter_mut().zip(before) {
            b.at.y += self.heights.height_at(b.at.x, b.at.z) - before;
        }
        self.clear_roads();
    }

    /// Hauteur du sol sous chaque bloc.
    fn under_rocks(&self) -> Vec<f32> {
        (self.rocks.iter())
            .map(|b| self.heights.height_at(b.at.x, b.at.z))
            .collect()
    }

    /// Ajoute une route ou une rivière (appliquée aussitôt au terrain).
    ///
    /// # Errors
    /// Spline invalide ou couche `road` / `sand` absente.
    pub fn add_spline(&mut self, mut spline: TerrainSpline) -> Result<usize, TerrainError> {
        let under = self.under_rocks();
        let changed = spline.apply(&mut self.heights, Some(&mut self.layers), self.water_level)?;
        self.carry_rocks(&under);
        self.splines.push(spline);
        Ok(changed)
    }

    /// Trouve la rivière et ses affluents sur le relief, fait naître ses méandres, creuse son lit
    /// et bâtit son delta. Remplace le réseau précédent.
    ///
    /// # Errors
    /// Terrain trop petit ou trop plat pour porter une rivière.
    pub fn add_rivers(&mut self, wish: &RiverWish) -> Result<Rivers, TerrainError> {
        let rivers = self.dig_rivers(wish)?;
        self.set_rivers(&rivers);
        Ok(rivers)
    }

    /// Comme [`Self::add_rivers`], le relief seul.
    pub(crate) fn dig_rivers(&mut self, wish: &RiverWish) -> Result<Rivers, TerrainError> {
        let seed = wish.seed;
        let mut rivers =
            Rivers::found(&self.heights, self.water_level, wish.rain, wish.width, seed)?;
        rivers.ripen(&self.heights, wish.age, seed);
        rivers.add_falls(wish.falls as usize, wish.fall_height);
        rivers.carve(&mut self.heights);
        Ok(rivers)
    }

    /// Réseau de rivières du terrain, s'il en a un né du relief.
    #[must_use]
    pub fn rivers(&self) -> Option<Rivers> {
        Rivers::from_splines(&self.splines, self.water_level)
    }

    /// Range `rivers` dans le terrain et repeint le sol.
    pub fn set_rivers(&mut self, rivers: &Rivers) {
        self.live = None;
        self.splines.retain(|s| s.bed.is_none());
        self.splines.splice(0..0, rivers.to_splines());
        self.auto_paint();
    }

    /// Confie au calcul en jeu la rivière principale et ses bras, dès que son lit fait trois
    /// cases de `cell` mètres. Renvoie le rectangle à couvrir et le point de départ.
    ///
    /// # Errors
    /// Pas de rivière née du relief, ou lit trop étroit pour cette case.
    pub fn make_live(&mut self, cell: f32) -> Result<(LiveWater, u32), TerrainError> {
        let (low, high) = (
            self.heights.origin(),
            self.heights.origin() + self.heights.size(),
        );
        let mut from = None;
        let (mut min, mut max) = (Vec2::MAX, Vec2::MIN);
        let mut margin = 0.0f32;
        for spline in &mut self.splines {
            let Some(bed) = &mut spline.bed else { continue };
            let start = match bed.role {
                Role::Main => (0..bed.flows.len()).find(|k| bed.half_width(*k) * 2.0 >= cell * 3.0),
                Role::Arm => Some(0),
                _ => continue,
            };
            bed.live_from = start.map(|k| k as u32);
            let Some(start) = start else { continue };
            if bed.role == Role::Main {
                from = bed.live_from;
                // Place pour la crue, et pour les virages qui se déplacent.
                margin = (spline.width * 6.0).max(cell * 16.0);
            }
            for p in &spline.points[start..] {
                min = min.min(Vec2::from(*p));
                max = max.max(Vec2::from(*p));
            }
        }
        let from = from.ok_or_else(|| {
            TerrainError::Invalid(format!(
                "aucune rivière née du relief de plus de {:.1} m de large (trois cases de {cell} m) \
                 : créer la rivière d'abord, ou prendre une case plus petite",
                cell * 3.0
            ))
        })?;
        // Calé sur les points de la carte : le sol de l'eau est celui du terrain.
        let snap = |v: Vec2| ((v - low) / cell).round() * cell + low;
        let live = LiveWater {
            min: snap((min - margin).max(low + cell)).to_array(),
            max: snap((max + margin).min(high - cell)).to_array(),
        };
        self.live = Some(live);
        Ok((live, from))
    }

    /// Niveau de l'eau à verser au départ dans l'étendue calculée en jeu, par case : `size` cases
    /// de `cell` mètres depuis `origin`. `NEG_INFINITY` au sec.
    #[must_use]
    pub fn live_water(&self, origin: Vec2, size: [u32; 2], cell: f32) -> Vec<f32> {
        let [w, h] = size.map(|s| s as usize);
        let sea = self.live.map_or(f32::NEG_INFINITY, |_| self.water_level);
        let mut out = vec![sea; w * h];
        let mut near = vec![f32::INFINITY; w * h];
        for spline in &self.splines {
            let Some(bed) = &spline.bed else { continue };
            let Some(start) = bed.live_from else { continue };
            for k in start as usize..spline.points.len().saturating_sub(1) {
                let (a, b) = (
                    Vec2::from(spline.points[k]),
                    Vec2::from(spline.points[k + 1]),
                );
                let reach = bed.half_width(k) + cell;
                let low = ((a.min(b) - reach - origin) / cell).max(Vec2::ZERO);
                let high = ((a.max(b) + reach - origin) / cell).max(Vec2::ZERO);
                for z in low.y as usize..(high.y as usize + 1).min(h) {
                    for x in low.x as usize..(high.x as usize + 1).min(w) {
                        let p = origin + Vec2::new(x as f32 + 0.5, z as f32 + 0.5) * cell;
                        let ab = b - a;
                        let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
                        let far = p.distance(a + ab * t);
                        let at = z * w + x;
                        if far <= reach && far < near[at] {
                            near[at] = far;
                            let level = bed.water[k] + (bed.water[k + 1] - bed.water[k]) * t;
                            out[at] = level.max(sea);
                        }
                    }
                }
            }
        }
        out
    }

    /// Fait entrer l'usure du jeu dans le relief : c'est désormais le sol de départ.
    pub fn keep_wear(&mut self, wear: &TerrainWear) {
        if wear.is_empty() {
            return;
        }
        for j in 0..self.heights.rows() {
            for i in 0..self.heights.cols() {
                let at = self.heights.sample_pos(i, j);
                let rise = wear.at(at.x, at.y);
                if rise != 0.0 {
                    self.heights
                        .set(i, j, self.heights.get(i as isize, j as isize) + rise);
                }
            }
        }
    }

    /// Laisse passer `years` années sur les rivières et les versants.
    ///
    /// # Errors
    /// Terrain sans rivière née du relief, durée hors de 1 à 100 000 ans.
    pub fn age(&mut self, years: f32) -> Result<Ledger, TerrainError> {
        if !(1.0..=100_000.0).contains(&years) {
            return Err(TerrainError::Invalid(format!(
                "durée de {years} ans invalide (de 1 à 100 000)"
            )));
        }
        let Some(mut rivers) = self.rivers() else {
            return Err(TerrainError::Invalid(
                "ce terrain n'a pas de rivière née du relief : en créer une d'abord \
                 (outil river_create ou relief « watershed »)"
                    .into(),
            ));
        };
        let ledger = rivers.advance(&mut self.heights, years);
        self.set_rivers(&rivers);
        Ok(ledger)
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
