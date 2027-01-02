//! Fichiers de la lumière précalculée : `nom.selight` (TOML lisible : place, réglages, lumière du
//! calcul, bilan) et `nom.selight.bin` (les texels, compressés).

use glam::{DVec3, UVec3};
use serde::{Deserialize, Serialize};

use super::{AirGrid, BakeSettings, BakeStats, BakedLight, LightKey, WIDTH};

/// Version du format.
const VERSION: u32 = 1;
const ZSTD_LEVEL: i32 = 12;
/// Rangées au plus : ce que lit toute carte graphique.
const MOST_ROWS: u32 = 8192;

/// Fichier de lumière illisible.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BakedLightFileError {
    /// Texte TOML invalide.
    #[error("fichier .selight illisible : {0}")]
    Text(String),
    /// Version inconnue.
    #[error(
        "fichier .selight de version {0}, ce moteur lit la version {VERSION} : refaire le calcul de la lumière"
    )]
    Version(u32),
    /// Données abîmées ou d'un autre calcul.
    #[error("données .selight.bin inutilisables : {0} ; refaire le calcul de la lumière")]
    Data(String),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    version: u32,
    /// Empreinte des données, en hexadécimal.
    data: String,
    corner: [f64; 3],
    voxel: f32,
    bricks: [u32; 3],
    scale: f32,
    rows: u32,
    air: AirGrid,
    settings: BakeSettings,
    stats: BakeStats,
    light: LightKey,
}

impl BakedLight {
    /// Texte du `.selight` et contenu du `.selight.bin`.
    ///
    /// # Errors
    /// Compression impossible.
    pub fn to_files(
        &self,
        settings: &BakeSettings,
    ) -> Result<(String, Vec<u8>), BakedLightFileError> {
        let sheet = Sheet {
            version: VERSION,
            data: format!("{:016x}", self.id),
            corner: self.corner.to_array(),
            voxel: self.voxel,
            bricks: self.bricks.to_array(),
            scale: self.scale,
            rows: self.rows(),
            air: self.air,
            settings: *settings,
            stats: self.stats,
            light: self.key.clone(),
        };
        let text = toml::to_string(&sheet).map_err(|e| BakedLightFileError::Text(e.to_string()))?;
        let raw: Vec<u8> = self.texels.iter().flat_map(|t| t.to_le_bytes()).collect();
        let data = zstd::bulk::compress(&raw, ZSTD_LEVEL)
            .map_err(|e| BakedLightFileError::Data(e.to_string()))?;
        Ok((text, data))
    }

    /// Relit ce qu'a écrit [`Self::to_files`].
    ///
    /// # Errors
    /// Texte, version ou données invalides.
    pub fn from_files(text: &str, data: &[u8]) -> Result<Self, BakedLightFileError> {
        #[derive(Deserialize)]
        struct Head {
            version: u32,
        }
        let text_error = |e: toml::de::Error| BakedLightFileError::Text(e.to_string());
        let head: Head = toml::from_str(text).map_err(text_error)?;
        if head.version != VERSION {
            return Err(BakedLightFileError::Version(head.version));
        }
        let sheet: Sheet = toml::from_str(text).map_err(text_error)?;
        let bad = |why: &str| BakedLightFileError::Data(why.to_owned());
        if sheet.rows == 0 || sheet.rows > MOST_ROWS {
            return Err(bad("taille impossible"));
        }
        let size = (sheet.rows * WIDTH) as usize * 4;
        let raw = zstd::bulk::decompress(data, size).map_err(|e| bad(&e.to_string()))?;
        if raw.len() != size {
            return Err(bad("fichier incomplet"));
        }
        let finite = sheet.corner.iter().all(|c| c.is_finite())
            && sheet.scale.is_finite()
            && sheet.scale > 0.0
            && sheet.air.start.iter().all(|c| c.is_finite());
        let product = |c: [u32; 3]| c.iter().map(|n| u64::from(*n)).product::<u64>();
        let texels = u64::from(sheet.rows) * u64::from(WIDTH);
        let inside = product(sheet.bricks) <= texels
            && u64::from(sheet.air.first) + product(sheet.air.counts) * 8 <= texels;
        if !finite || !(sheet.voxel > 0.0 && sheet.air.spacing > 0.0) || !inside {
            return Err(bad("grille impossible"));
        }
        let mut out = Self {
            corner: DVec3::from(sheet.corner),
            voxel: sheet.voxel,
            bricks: UVec3::from(sheet.bricks),
            air: sheet.air,
            scale: sheet.scale,
            texels: raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes(*b))
                .collect(),
            id: 0,
            key: sheet.light,
            stats: sheet.stats,
        };
        out.stamp();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn files_come_back_whole_and_refuse_damage() {
        let mut light = BakedLight {
            corner: DVec3::new(-12.0, 0.0, 4096.0),
            voxel: 0.25,
            bricks: UVec3::new(3, 1, 2),
            air: AirGrid {
                start: [0.1, 0.2, 0.3],
                spacing: 1.5,
                counts: [2, 2, 2],
                first: 64,
            },
            scale: 1.0,
            texels: (0..WIDTH * 2).collect(),
            id: 0,
            key: LightKey::default(),
            stats: BakeStats::default(),
        };
        light.stamp();
        let (text, data) = light.to_files(&BakeSettings::default()).unwrap();
        assert!(text.contains("version = 1"), "{text}");
        assert_eq!(BakedLight::from_files(&text, &data).unwrap(), light);
        assert!(BakedLight::from_files(&text, &data[..data.len() / 2]).is_err());
        let huge = text.replace("bricks = [3, 1, 2]", "bricks = [3000, 1000, 2000]");
        assert_ne!(huge, text);
        assert!(BakedLight::from_files(&huge, &data).is_err());
        let later = text.replace("version = 1", "version = 9");
        assert!(matches!(
            BakedLight::from_files(&later, &data),
            Err(BakedLightFileError::Version(9))
        ));
    }
}
