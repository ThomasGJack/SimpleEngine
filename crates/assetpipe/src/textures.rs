//! Conversion des textures PNG en KTX2 BC7 (+ supercompression zstd).
//!
//! BC7 divise par 4 la mémoire vidéo d'une texture (1 octet par pixel au lieu de 4) et se
//! lit directement par le GPU. Le pixel art (filtre `nearest`) reste en PNG par défaut : la
//! compression par blocs y ajoute des artefacts visibles.

use std::path::Path;

use se_render::ktx2::{Ktx2Texture, TextureFormat, encode_bc7, write_ktx2};
use serde::{Deserialize, Serialize};

use crate::PipeError;

/// Politique de compression des textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureMode {
    /// BC7 pour les textures filtrées en linéaire d'au moins [`AUTO_MIN_SIDE`] pixels ;
    /// le pixel art reste en PNG.
    #[default]
    Auto,
    /// BC7 pour toutes les textures compatibles (côtés multiples de 4).
    Bc7,
    /// Aucune conversion.
    Png,
}

impl TextureMode {
    /// Lit « auto », « bc7 » ou « png ».
    ///
    /// # Errors
    /// Valeur inconnue (avec les valeurs acceptées).
    pub fn parse(text: &str) -> Result<Self, PipeError> {
        match text {
            "auto" => Ok(Self::Auto),
            "bc7" => Ok(Self::Bc7),
            "png" | "none" => Ok(Self::Png),
            other => Err(PipeError::Invalid {
                what: "compression des textures".to_owned(),
                reason: format!("« {other} » inconnu ; valeurs acceptées : auto, bc7, png"),
            }),
        }
    }
}

/// Côté minimal d'une texture convertie en mode `auto`.
pub const AUTO_MIN_SIDE: u32 = 64;

/// Résultat de la conversion d'une texture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompressedTexture {
    /// Fichier source.
    pub source: String,
    /// Fichier KTX2 écrit.
    pub output: String,
    /// Taille du PNG.
    pub png_bytes: u64,
    /// Taille du KTX2.
    pub ktx2_bytes: u64,
    /// Mémoire vidéo en RGBA puis en BC7.
    pub vram_before: u64,
    /// Mémoire vidéo en BC7.
    pub vram_after: u64,
}

/// Encode une image RGBA en fichier KTX2 BC7 supercompressé zstd.
///
/// # Errors
/// Côtés non multiples de 4.
pub fn rgba_to_ktx2(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, PipeError> {
    let blocks = encode_bc7(width, height, rgba).map_err(|e| PipeError::Invalid {
        what: "compression BC7".to_owned(),
        reason: e.to_string(),
    })?;
    write_ktx2(
        &Ktx2Texture {
            width,
            height,
            format: TextureFormat::Bc7Srgb,
            data: blocks,
        },
        true,
    )
    .map_err(|e| PipeError::Invalid {
        what: "écriture KTX2".to_owned(),
        reason: e.to_string(),
    })
}

/// Dimensions d'un PNG sans le décoder entièrement.
///
/// # Errors
/// Image illisible.
pub fn png_size(path: &Path) -> Result<(u32, u32), PipeError> {
    image::image_dimensions(path).map_err(|e| PipeError::Invalid {
        what: path.display().to_string(),
        reason: format!("image illisible : {e}"),
    })
}

/// `true` si la texture `(w, h)` doit être convertie selon `mode` (`linear` : filtre
/// linéaire du projet).
#[must_use]
pub fn should_compress(mode: TextureMode, w: u32, h: u32, linear: bool) -> bool {
    let blocks_ok = w.is_multiple_of(4) && h.is_multiple_of(4) && w > 0 && h > 0;
    match mode {
        TextureMode::Png => false,
        TextureMode::Bc7 => blocks_ok,
        TextureMode::Auto => blocks_ok && linear && w.min(h) >= AUTO_MIN_SIDE,
    }
}

/// Convertit `assets/rel` (PNG) en `<même nom>.ktx2` à côté. Le PNG n'est pas supprimé.
///
/// # Errors
/// Image illisible ou dimensions incompatibles.
pub fn compress_file(assets: &Path, rel: &str) -> Result<CompressedTexture, PipeError> {
    let path = assets.join(rel);
    let img = image::open(&path)
        .map_err(|e| PipeError::Invalid {
            what: rel.to_owned(),
            reason: format!("image illisible : {e}"),
        })?
        .into_rgba8();
    let (w, h) = img.dimensions();
    let bytes = rgba_to_ktx2(w, h, img.as_raw()).map_err(|e| PipeError::Invalid {
        what: rel.to_owned(),
        reason: e.to_string(),
    })?;
    let output = ktx2_path(rel);
    let out_path = assets.join(&output);
    std::fs::write(&out_path, &bytes).map_err(|e| PipeError::io(&out_path, &e))?;
    let png_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let pixels = u64::from(w) * u64::from(h);
    Ok(CompressedTexture {
        source: rel.to_owned(),
        output,
        png_bytes,
        ktx2_bytes: bytes.len() as u64,
        vram_before: pixels * 4,
        vram_after: pixels,
    })
}

/// `img/a.png` → `img/a.ktx2`.
#[must_use]
pub fn ktx2_path(rel: &str) -> String {
    match rel.rsplit_once('.') {
        Some((stem, _)) => format!("{stem}.ktx2"),
        None => format!("{rel}.ktx2"),
    }
}
