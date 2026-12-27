//! Fichier `.seterrain` (JSON versionné) et données lourdes à côté : hauteurs en PNG 16 bits
//! niveaux de gris, poids des couches en PNG RGBA (4 couches par image), trous en PNG 8 bits.

use std::io::Cursor;
use std::path::Path;

use glam::Vec2;
use image::{DynamicImage, ImageBuffer, ImageFormat, Luma, Rgba};
use serde::{Deserialize, Serialize};

use crate::layers::{LayerDef, PaintRules};
use crate::river::net::LiveWater;
use crate::rock::blocks::Boulder;
use crate::{Cave, Heightmap, Layers, Terrain, TerrainError, TerrainRecipe, TerrainSpline};

/// Version du format `.seterrain`.
pub const TERRAIN_VERSION: u32 = 1;
/// Extension des fichiers de terrain.
pub const TERRAIN_EXTENSION: &str = "seterrain";

/// Contenu JSON d'un `.seterrain`. Les chemins sont relatifs au dossier du fichier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainFile {
    /// Version du format ([`TERRAIN_VERSION`]).
    pub version: u32,
    /// Nom du terrain.
    pub name: String,
    /// Compteur de modifications.
    #[serde(default)]
    pub revision: u64,
    /// Taille (x, z) en mètres.
    pub size: [f32; 2],
    /// Mètres par échantillon.
    pub resolution: f32,
    /// Coin (x, z) minimal (nord-ouest).
    pub origin: [f32; 2],
    /// Échantillons (colonnes, lignes).
    pub samples: [usize; 2],
    /// Niveau de l'eau.
    pub water_level: f32,
    /// Hauteurs min et max : le PNG 16 bits code cet intervalle.
    pub height_range: [f32; 2],
    /// PNG 16 bits des hauteurs.
    pub heights: String,
    /// PNG RGBA des poids (couches 0-3, puis 4-7).
    pub weights: Vec<String>,
    /// PNG 8 bits des trous (255 = trou).
    pub holes: String,
    /// Couches de texture.
    pub layers: Vec<LayerDef>,
    /// Règles de peinture automatique.
    #[serde(default)]
    pub rules: PaintRules,
    /// Routes et rivières.
    #[serde(default)]
    pub splines: Vec<TerrainSpline>,
    /// Grottes.
    #[serde(default)]
    pub caves: Vec<Cave>,
    /// Blocs posés, une ligne chacun.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rocks: Vec<Boulder>,
    /// Recette d'origine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<TerrainRecipe>,
    /// Eau calculée en jeu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveWater>,
}

fn encode_png(image: &DynamicImage, what: &str) -> Result<Vec<u8>, TerrainError> {
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| TerrainError::format(what, e))?;
    Ok(out.into_inner())
}

fn decode_png(bytes: &[u8], what: &str) -> Result<DynamicImage, TerrainError> {
    image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .map_err(|e| TerrainError::format(what, e))
}

/// Noms des fichiers d'un terrain : `<stem>.seterrain`, `<stem>.heights.png`…
#[must_use]
pub fn data_file_names(stem: &str, layer_count: usize) -> (String, String, Vec<String>, String) {
    (
        format!("{stem}.{TERRAIN_EXTENSION}"),
        format!("{stem}.heights.png"),
        (0..layer_count.div_ceil(4))
            .map(|k| format!("{stem}.weights{k}.png"))
            .collect(),
        format!("{stem}.holes.png"),
    )
}

impl Terrain {
    /// Fichiers du terrain (nom relatif au dossier du `.seterrain`, contenu), le
    /// `.seterrain` en premier. `stem` = nom de fichier sans extension.
    ///
    /// # Errors
    /// Encodage PNG impossible.
    pub fn to_files(&self, stem: &str) -> Result<Vec<(String, Vec<u8>)>, TerrainError> {
        let h = &self.heights;
        let (cols, rows) = (h.cols(), h.rows());
        let (lo, mut hi) = h.min_max();
        if hi - lo < 0.01 {
            hi = lo + 1.0;
        }
        let (json_name, heights_name, weight_names, holes_name) =
            data_file_names(stem, self.layers.defs().len());
        let q: Vec<u16> = h
            .data()
            .iter()
            .map(|v| {
                (((v - lo) / (hi - lo)) * 65535.0)
                    .round()
                    .clamp(0.0, 65535.0) as u16
            })
            .collect();
        let img = ImageBuffer::<Luma<u16>, Vec<u16>>::from_raw(cols as u32, rows as u32, q)
            .ok_or_else(|| TerrainError::format(&heights_name, "taille incohérente"))?;
        let mut files = vec![(
            heights_name.clone(),
            encode_png(&DynamicImage::ImageLuma16(img), &heights_name)?,
        )];
        let n = self.layers.defs().len();
        let raw = self.layers.raw();
        for (k, name) in weight_names.iter().enumerate() {
            let mut px = vec![0u8; cols * rows * 4];
            for s in 0..cols * rows {
                for c in 0..4 {
                    let layer = k * 4 + c;
                    if layer < n {
                        px[s * 4 + c] = raw[s * n + layer];
                    }
                }
            }
            let img = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(cols as u32, rows as u32, px)
                .ok_or_else(|| TerrainError::format(name, "taille incohérente"))?;
            files.push((
                name.clone(),
                encode_png(&DynamicImage::ImageRgba8(img), name)?,
            ));
        }
        let holes: Vec<u8> = self
            .holes
            .iter()
            .map(|b| if *b { 255 } else { 0 })
            .collect();
        let img = ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(cols as u32, rows as u32, holes)
            .ok_or_else(|| TerrainError::format(&holes_name, "taille incohérente"))?;
        files.push((
            holes_name.clone(),
            encode_png(&DynamicImage::ImageLuma8(img), &holes_name)?,
        ));
        let size = h.size();
        let file = TerrainFile {
            version: TERRAIN_VERSION,
            name: self.name.clone(),
            revision: self.revision,
            size: [size.x, size.y],
            resolution: h.spacing(),
            origin: h.origin().to_array(),
            samples: [cols, rows],
            water_level: self.water_level,
            height_range: [lo, hi],
            heights: heights_name,
            weights: weight_names,
            holes: holes_name,
            layers: self.layers.defs().to_vec(),
            rules: self.rules,
            splines: self.splines.clone(),
            caves: self.caves.clone(),
            rocks: self.rocks.clone(),
            recipe: self.recipe.clone(),
            live: self.live,
        };
        let json =
            serde_json::to_string_pretty(&file).map_err(|e| TerrainError::format(&json_name, e))?;
        files.insert(0, (json_name, json.into_bytes()));
        Ok(files)
    }

    /// Relit un terrain : `json` = contenu du `.seterrain` (`origin` pour les messages),
    /// `read` lit un fichier voisin par son nom relatif.
    ///
    /// # Errors
    /// JSON invalide, version inconnue, PNG absent ou de mauvaise taille.
    pub fn from_files(
        json: &str,
        origin: &str,
        mut read: impl FnMut(&str) -> Result<Vec<u8>, TerrainError>,
    ) -> Result<Self, TerrainError> {
        let file: TerrainFile =
            serde_json::from_str(json).map_err(|e| TerrainError::format(origin, e))?;
        if file.version != TERRAIN_VERSION {
            return Err(TerrainError::format(
                origin,
                format!(
                    "version {} non prise en charge (attendue : {TERRAIN_VERSION})",
                    file.version
                ),
            ));
        }
        for cave in &file.caves {
            cave.validate()?;
        }
        for spline in &file.splines {
            spline.validate()?;
        }
        let [cols, rows] = file.samples;
        let check = |img: &DynamicImage, name: &str| {
            if (img.width() as usize, img.height() as usize) == (cols, rows) {
                Ok(())
            } else {
                Err(TerrainError::format(
                    name,
                    format!(
                        "image {}×{}, {cols}×{rows} attendue",
                        img.width(),
                        img.height()
                    ),
                ))
            }
        };
        let img = decode_png(&read(&file.heights)?, &file.heights)?;
        check(&img, &file.heights)?;
        let [lo, hi] = file.height_range;
        let data: Vec<f32> = img
            .into_luma16()
            .into_raw()
            .into_iter()
            .map(|q| lo + f32::from(q) / 65535.0 * (hi - lo))
            .collect();
        let heights =
            Heightmap::from_data(cols, rows, file.resolution, Vec2::from(file.origin), data)?;
        let n = file.layers.len();
        if file.weights.len() != n.div_ceil(4) {
            return Err(TerrainError::format(
                origin,
                format!(
                    "{} images de poids pour {n} couches ({} attendues)",
                    file.weights.len(),
                    n.div_ceil(4)
                ),
            ));
        }
        let mut raw = vec![0u8; cols * rows * n];
        for (k, name) in file.weights.iter().enumerate() {
            let img = decode_png(&read(name)?, name)?;
            check(&img, name)?;
            let px = img.into_rgba8().into_raw();
            for s in 0..cols * rows {
                for c in 0..4 {
                    let layer = k * 4 + c;
                    if layer < n {
                        raw[s * n + layer] = px[s * 4 + c];
                    }
                }
            }
        }
        let layers = Layers::from_weights(file.layers, cols, rows, raw)?;
        let img = decode_png(&read(&file.holes)?, &file.holes)?;
        check(&img, &file.holes)?;
        let holes = img
            .into_luma8()
            .into_raw()
            .into_iter()
            .map(|v| v >= 128)
            .collect();
        Ok(Self {
            name: file.name,
            heights,
            layers,
            holes,
            water_level: file.water_level,
            rules: file.rules,
            splines: file.splines,
            caves: file.caves,
            rocks: file.rocks,
            recipe: file.recipe,
            live: file.live,
            revision: file.revision,
        })
    }

    /// Charge un `.seterrain` et ses images voisines.
    ///
    /// # Errors
    /// Voir [`Self::from_files`].
    pub fn load(path: &Path) -> Result<Self, TerrainError> {
        let json =
            std::fs::read_to_string(path).map_err(|e| TerrainError::io(path.display(), e))?;
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        Self::from_files(&json, &path.display().to_string(), |name| {
            let p = dir.join(name);
            std::fs::read(&p).map_err(|e| TerrainError::io(p.display(), e))
        })
    }

    /// Écrit le terrain dans `path` (`.seterrain`) et ses images à côté.
    ///
    /// # Errors
    /// Extension incorrecte, encodage ou écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), TerrainError> {
        let stem = stem_of(path)?;
        let dir = path.parent().unwrap_or(Path::new(""));
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir).map_err(|e| TerrainError::io(dir.display(), e))?;
        }
        for (name, bytes) in self.to_files(&stem)? {
            let p = dir.join(name);
            std::fs::write(&p, bytes).map_err(|e| TerrainError::io(p.display(), e))?;
        }
        Ok(())
    }
}

/// Nom de fichier sans extension d'un chemin `.seterrain`.
///
/// # Errors
/// Extension autre que `.seterrain`.
pub fn stem_of(path: &Path) -> Result<String, TerrainError> {
    if path.extension().is_none_or(|e| e != TERRAIN_EXTENSION) {
        return Err(TerrainError::Invalid(format!(
            "« {} » : extension .{TERRAIN_EXTENSION} attendue",
            path.display()
        )));
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or_else(|| {
            TerrainError::Invalid(format!("« {} » : nom de fichier vide", path.display()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Feature, SplineKind};

    #[test]
    fn round_trip_keeps_everything() {
        let recipe = TerrainRecipe {
            size: [400.0, 300.0],
            resolution: 4.0,
            features: vec![
                Feature::Hill {
                    center: [0.0, 0.0],
                    radius: 100.0,
                    height: 60.0,
                },
                Feature::Road {
                    points: vec![[-190.0, 100.0], [190.0, 100.0]],
                    width: 6.0,
                },
                Feature::Cave {
                    points: vec![[0.0, 30.0, 0.0], [20.0, 25.0, 0.0]],
                    near: None,
                    radius: 4.0,
                    length: 20.0,
                },
            ],
            ..TerrainRecipe::default()
        };
        let mut t = recipe.generate().unwrap();
        t.revision = 7;
        let dir = std::env::temp_dir().join(format!("se_terrain_rt_{}", std::process::id()));
        let path = dir.join("cartes/ile.seterrain");
        t.save(&path).unwrap();
        assert!(dir.join("cartes/ile.heights.png").exists());
        assert!(dir.join("cartes/ile.weights1.png").exists());
        let back = Terrain::load(&path)
            .unwrap_or_else(|e| panic!("{e}\n{}", std::fs::read_to_string(&path).unwrap()));
        let (lo, hi) = t.heights.min_max();
        let tol = (hi - lo) / 65535.0 + 1e-4;
        for (a, b) in t.heights.data().iter().zip(back.heights.data()) {
            assert!((a - b).abs() <= tol, "{a} {b}");
        }
        assert_eq!(back.layers, t.layers);
        assert_eq!(back.holes, t.holes);
        assert_eq!(back.splines, t.splines);
        assert_eq!(back.splines[0].kind, SplineKind::Road);
        assert_eq!(back.caves, t.caves);
        assert_eq!(back.recipe, t.recipe);
        assert_eq!(back.revision, 7);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"version\": 1"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn errors_are_readable() {
        let err =
            Terrain::from_files("{\"version\": 9}", "x.seterrain", |_| Ok(Vec::new())).unwrap_err();
        assert!(err.to_string().contains("x.seterrain"), "{err}");
        assert!(
            stem_of(Path::new("a/b.json"))
                .unwrap_err()
                .to_string()
                .contains(".seterrain")
        );
        let err = Terrain::load(Path::new("/nulle/part.seterrain")).unwrap_err();
        assert!(err.to_string().contains("/nulle/part.seterrain"));
    }
}
