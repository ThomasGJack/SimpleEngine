//! Conversion des images en KTX2 (+ supercompression zstd), dans le format que lit la machine
//! visée (phase 134).
//!
//! | | PC | Mobile | Android ancien |
//! |---|---|---|---|
//! | couleur | BC7 | ASTC 4×4 | ETC2 |
//! | normales | BC5 | ASTC 4×4, deux canaux | EAC RG |
//! | HDR | BC6H | RGB9E5 | RGB9E5 |
//!
//! Une texture compressée prend 4 fois moins de mémoire vidéo (8 fois pour une couleur
//! opaque en ETC2) et se lit directement par le GPU. Le pixel art (filtre `nearest`) reste
//! en PNG par défaut : la compression par blocs y ajoute des artefacts visibles.

use std::path::Path;

use se_render::image_pyramid;
use se_render::ktx2::{
    Ktx2Texture, TextureFormat, encode_hdr, encode_image, read_ktx2, write_ktx2,
};
use serde::{Deserialize, Serialize};

use crate::PipeError;

/// Politique de compression des textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureMode {
    /// Compression des textures filtrées en linéaire d'au moins [`AUTO_MIN_SIDE`] pixels ;
    /// le pixel art reste en PNG.
    #[default]
    Auto,
    /// Compression de toutes les textures compatibles (côtés multiples de 4).
    #[serde(alias = "bc7")]
    Compressed,
    /// Aucune conversion.
    Png,
}

impl TextureMode {
    /// Lit « auto », « compressed » (ou « bc7 », son nom d'avant la phase 134) ou « png ».
    ///
    /// # Errors
    /// Valeur inconnue (avec les valeurs acceptées).
    pub fn parse(text: &str) -> Result<Self, PipeError> {
        match text {
            "auto" => Ok(Self::Auto),
            "compressed" | "bc7" => Ok(Self::Compressed),
            "png" | "none" => Ok(Self::Png),
            other => Err(PipeError::Invalid {
                what: "compression des textures".to_owned(),
                reason: format!("« {other} » inconnu ; valeurs acceptées : auto, compressed, png"),
            }),
        }
    }
}

/// Famille de machines visée : elle fixe le format des textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureTarget {
    /// Windows, Linux, macOS, Steam Deck : BC7, BC5, BC6H.
    #[default]
    Pc,
    /// Téléphones et tablettes depuis 2015 environ : ASTC.
    Mobile,
    /// Tout Android depuis OpenGL ES 3.0 : ETC2 et EAC.
    MobileEtc2,
}

impl TextureTarget {
    /// Noms acceptés par [`Self::parse`].
    pub const NAMES: [&str; 3] = ["pc", "mobile", "mobile_etc2"];

    /// Nom (voir [`Self::NAMES`]).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pc => "pc",
            Self::Mobile => "mobile",
            Self::MobileEtc2 => "mobile_etc2",
        }
    }

    /// Lit le nom d'une famille de machines.
    ///
    /// # Errors
    /// Nom inconnu, avec ceux qui sont acceptés.
    pub fn parse(text: &str) -> Result<Self, PipeError> {
        [Self::Pc, Self::Mobile, Self::MobileEtc2]
            .into_iter()
            .find(|t| t.name() == text)
            .ok_or_else(|| PipeError::Invalid {
                what: "machine visée par les textures".to_owned(),
                reason: format!(
                    "« {text} » inconnu ; valeurs acceptées : {}",
                    Self::NAMES.join(", ")
                ),
            })
    }

    /// Format d'une texture : `opaque` si aucun pixel n'est transparent.
    #[must_use]
    pub const fn format(self, usage: TextureUsage, opaque: bool) -> TextureFormat {
        match (self, usage) {
            (Self::Pc, TextureUsage::Color) => TextureFormat::Bc7Srgb,
            (Self::Pc, TextureUsage::Normal) => TextureFormat::Bc5Unorm,
            (Self::Mobile, TextureUsage::Color) => TextureFormat::Astc4x4Srgb,
            (Self::Mobile, TextureUsage::Normal) => TextureFormat::Astc4x4Unorm,
            (Self::MobileEtc2, TextureUsage::Color) if opaque => TextureFormat::Etc2RgbSrgb,
            (Self::MobileEtc2, TextureUsage::Color) => TextureFormat::Etc2RgbaSrgb,
            (Self::MobileEtc2, TextureUsage::Normal) => TextureFormat::EacRgUnorm,
        }
    }
}

/// Rôle d'une image 8 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureUsage {
    /// Couleur (sRGB, transparence possible).
    #[default]
    Color,
    /// Normal map : rouge et vert gardés, le bleu se recalcule à l'affichage.
    Normal,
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
    /// Format choisi, ex. « ASTC 4×4 sRGB ».
    pub format: String,
    /// Taille de l'image source.
    pub png_bytes: u64,
    /// Taille du KTX2.
    pub ktx2_bytes: u64,
    /// Mémoire vidéo sans compression.
    pub vram_before: u64,
    /// Mémoire vidéo une fois compressée.
    pub vram_after: u64,
}

fn invalid(what: &str, e: &impl std::fmt::Display) -> PipeError {
    PipeError::Invalid {
        what: what.to_owned(),
        reason: e.to_string(),
    }
}

/// Encode une image RGBA en fichier KTX2 pour `target`. `mips` ajoute les images de moitié
/// en moitié, utiles aux modèles 3D (streaming). Renvoie le fichier et le format choisi.
///
/// # Errors
/// Côtés non multiples de 4.
pub fn rgba_to_ktx2(
    (width, height): (u32, u32),
    rgba: &[u8],
    target: TextureTarget,
    usage: TextureUsage,
    mips: bool,
) -> Result<(Vec<u8>, TextureFormat), PipeError> {
    let opaque = rgba.iter().skip(3).step_by(4).all(|a| *a == 255);
    let format = target.format(usage, opaque);
    let fail = |e| invalid(&format!("compression {}", format.name()), &e);
    let mut levels = vec![encode_image(format, width, height, rgba).map_err(fail)?];
    if mips {
        let image = se_render::ImageData::from_rgba(width, height, rgba.to_vec()).map_err(fail)?;
        for level in image_pyramid(&image) {
            let (w, h) = (level.width(), level.height());
            // Une image compressée a des côtés multiples de 4.
            if !w.is_multiple_of(4) || !h.is_multiple_of(4) {
                break;
            }
            levels.push(encode_image(format, w, h, level.rgba()).map_err(fail)?);
        }
    }
    let texture = Ktx2Texture {
        width,
        height,
        format,
        levels,
    };
    let file = write_ktx2(&texture, true).map_err(|e| invalid("écriture KTX2", &e))?;
    Ok((file, format))
}

/// Encode un PNG en mémoire (voir [`rgba_to_ktx2`]).
///
/// # Errors
/// Image illisible ou côtés non multiples de 4.
pub fn encode_png_bytes(
    png: &[u8],
    target: TextureTarget,
    usage: TextureUsage,
    mips: bool,
) -> Result<(Vec<u8>, TextureFormat), PipeError> {
    let image = image::load_from_memory(png)
        .map_err(|e| invalid("image illisible", &e))?
        .into_rgba8();
    rgba_to_ktx2(image.dimensions(), image.as_raw(), target, usage, mips)
}

/// Encode une image Radiance `.hdr` en KTX2 : BC6H sur PC, RGB9E5 sur mobile et pour des
/// côtés qui ne sont pas multiples de 4.
///
/// # Errors
/// Image illisible.
pub fn hdr_to_ktx2(
    hdr: &[u8],
    target: TextureTarget,
) -> Result<(Vec<u8>, TextureFormat), PipeError> {
    let (width, height, pixels) =
        se_render::decode_hdr_file(hdr, "image HDR").map_err(|e| invalid("image HDR", &e))?;
    let blocks = width.is_multiple_of(4) && height.is_multiple_of(4);
    let format = if target == TextureTarget::Pc && blocks {
        TextureFormat::Bc6hUfloat
    } else {
        TextureFormat::Rgb9e5Ufloat
    };
    let level = encode_hdr(format, width, height, &pixels)
        .map_err(|e| invalid(&format!("compression {}", format.name()), &e))?;
    let texture = Ktx2Texture {
        width,
        height,
        format,
        levels: vec![level],
    };
    let file = write_ktx2(&texture, true).map_err(|e| invalid("écriture KTX2", &e))?;
    Ok((file, format))
}

/// `true` pour une image Radiance `.hdr`.
#[must_use]
pub fn is_hdr(rel: &str) -> bool {
    rel.to_ascii_lowercase().ends_with(".hdr")
}

/// Convertit l'image `bytes` du fichier `rel` (PNG ou `.hdr`).
///
/// # Errors
/// Image illisible ou dimensions incompatibles.
pub fn encode_source(
    rel: &str,
    bytes: &[u8],
    target: TextureTarget,
    usage: TextureUsage,
) -> Result<(Vec<u8>, TextureFormat), PipeError> {
    if is_hdr(rel) {
        hdr_to_ktx2(bytes, target)
    } else {
        encode_png_bytes(bytes, target, usage, false)
    }
    .map_err(|e| invalid(rel, &e))
}

/// Bilan d'une conversion.
///
/// # Errors
/// KTX2 illisible.
pub fn describe(rel: &str, source: u64, ktx2: &[u8]) -> Result<CompressedTexture, PipeError> {
    let tex = read_ktx2(ktx2, rel).map_err(|e| invalid(rel, &e))?;
    Ok(CompressedTexture {
        source: rel.to_owned(),
        output: ktx2_path(rel),
        format: tex.format.name().to_owned(),
        png_bytes: source,
        ktx2_bytes: ktx2.len() as u64,
        // Sans compression : 4 octets par pixel, 8 pour une image HDR.
        vram_before: u64::from(tex.width)
            * u64::from(tex.height)
            * if tex.format.is_hdr() { 8 } else { 4 },
        vram_after: tex.levels.iter().map(|l| l.len() as u64).sum(),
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
        TextureMode::Compressed => blocks_ok,
        TextureMode::Auto => blocks_ok && linear && w.min(h) >= AUTO_MIN_SIDE,
    }
}

/// Convertit `assets/rel` (PNG ou `.hdr`) en `<même nom>.ktx2` à côté, en gardant le résultat
/// dans le dossier `cache`, au nom de l'empreinte de l'image : un build ne recompresse que
/// les images modifiées (phase 133). La source n'est pas supprimée. Le second résultat est
/// le nom de l'entrée du cache, s'il y en a un.
///
/// # Errors
/// Image illisible ou dimensions incompatibles. Un cache inutilisable est ignoré.
pub fn compress_file(
    assets: &Path,
    rel: &str,
    cache: Option<&Path>,
    target: TextureTarget,
    usage: TextureUsage,
) -> Result<(CompressedTexture, Option<String>), PipeError> {
    let path = assets.join(rel);
    let source = std::fs::read(&path).map_err(|e| PipeError::io(&path, &e))?;
    let kind = match usage {
        TextureUsage::Color => "color",
        TextureUsage::Normal => "normal",
    };
    let (bytes, entry) = cached(cache, &format!("{}-{kind}", target.name()), &source, || {
        encode_source(rel, &source, target, usage).map(|(bytes, _)| bytes)
    })?;
    let done = describe(rel, source.len() as u64, &bytes)?;
    let out_path = assets.join(&done.output);
    std::fs::write(&out_path, &bytes).map_err(|e| PipeError::io(&out_path, &e))?;
    Ok((done, entry))
}

/// Relit dans `cache` le résultat de `make` pour cette source, ou le calcule et le garde.
/// Renvoie aussi le nom de l'entrée.
///
/// # Errors
/// Celles de `make`. Un cache inutilisable est ignoré.
pub fn cached(
    cache: Option<&Path>,
    kind: &str,
    source: &[u8],
    make: impl FnOnce() -> Result<Vec<u8>, PipeError>,
) -> Result<(Vec<u8>, Option<String>), PipeError> {
    let Some(dir) = cache else {
        return Ok((make()?, None));
    };
    let name = format!(
        "{kind}-v{TEXTURE_CACHE_VERSION}-{}.ktx2",
        se_core::content_hash(source)
    );
    let path = dir.join(&name);
    if let Ok(bytes) = std::fs::read(&path) {
        return Ok((bytes, Some(name)));
    }
    let bytes = make()?;
    if std::fs::create_dir_all(dir).is_ok() {
        let _ = se_core::write_atomic(&path, &bytes);
    }
    Ok((bytes, Some(name)))
}

/// Version des encodeurs : à augmenter quand l'un change, pour ne plus relire l'ancien cache.
const TEXTURE_CACHE_VERSION: u32 = 2;

/// Réduit le PNG `assets/rel` si son plus grand côté dépasse `max`, en gardant ses
/// proportions. Les côtés sont arrondis à un multiple de 4 pour rester compressibles.
/// Renvoie la nouvelle taille, ou `None` si l'image tient déjà.
///
/// # Errors
/// Image illisible ou écriture impossible.
pub fn shrink_file(assets: &Path, rel: &str, max: u32) -> Result<Option<(u32, u32)>, PipeError> {
    let path = assets.join(rel);
    let (w, h) = png_size(&path)?;
    if w.max(h) <= max {
        return Ok(None);
    }
    let side = |v: u32| {
        let scaled = u64::from(v) * u64::from(max) / u64::from(w.max(h));
        u32::try_from(scaled / 4 * 4).unwrap_or(max).max(4)
    };
    let (nw, nh) = (side(w), side(h));
    let img = image::open(&path).map_err(|e| PipeError::Invalid {
        what: rel.to_owned(),
        reason: format!("image illisible : {e}"),
    })?;
    img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3)
        .into_rgba8()
        .save_with_format(&path, image::ImageFormat::Png)
        .map_err(|e| PipeError::Invalid {
            what: rel.to_owned(),
            reason: format!("écriture impossible : {e}"),
        })?;
    Ok(Some((nw, nh)))
}

/// `img/a.png` → `img/a.ktx2`.
#[must_use]
pub fn ktx2_path(rel: &str) -> String {
    match rel.rsplit_once('.') {
        Some((stem, _)) => format!("{stem}.ktx2"),
        None => format!("{rel}.ktx2"),
    }
}
