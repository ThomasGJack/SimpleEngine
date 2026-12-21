//! Cache disque des assets préparés (phase 101, Élan 4).
//!
//! Décoder un PNG (inflate + défiltrage) coûte cher au chargement. Une fois décodée, une
//! texture est rangée dans le cache sous forme de pixels RGBA compressés en zstd rapide,
//! nommée d'après l'empreinte du PNG d'origine : les lancements suivants relisent ces pixels
//! (plusieurs fois plus vite) au lieu de redécoder le PNG. Un asset modifié change
//! d'empreinte, donc l'ancienne entrée n'est plus jamais lue.
//!
//! Le cache est **désactivé par défaut** ; le runtime l'active avec
//! [`set_prepared_cache_dir`]. Toute erreur du cache (disque plein, fichier abîmé) est
//! ignorée : on retombe sur le décodage normal. Seules les images d'au moins
//! [`PREPARED_MIN_BYTES`] octets passent par le cache (les petites se décodent plus vite
//! qu'on ne lit un fichier).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::{ImageData, RenderError};

/// Taille minimale (octets du PNG) pour passer par le cache.
pub const PREPARED_MIN_BYTES: usize = 16 * 1024;

/// En-tête des fichiers du cache (format interne, version 1).
const MAGIC: &[u8; 8] = b"SEPREP01";

/// Niveau zstd des pixels : le plus rapide à relire.
const ZSTD_LEVEL: i32 = 1;

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Active (`Some(dossier)`) ou coupe (`None`) le cache des assets préparés.
pub fn set_prepared_cache_dir(dir: Option<PathBuf>) {
    if let Ok(mut current) = DIR.write() {
        *current = dir;
    }
}

/// Dossier du cache des assets préparés, s'il est actif.
#[must_use]
pub fn prepared_cache_dir() -> Option<PathBuf> {
    DIR.read().ok().and_then(|d| d.clone())
}

/// Empreinte 64 bits des octets (FNV-1a par mots de 8 octets, longueur comprise) : clé du
/// cache, pas une empreinte de sécurité.
#[must_use]
pub fn content_key(bytes: &[u8]) -> u64 {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ bytes.len() as u64;
    let (words, rest) = bytes.as_chunks::<8>();
    for word in words {
        hash = (hash ^ u64::from_le_bytes(*word)).wrapping_mul(PRIME);
    }
    for &b in rest {
        hash = (hash ^ u64::from(b)).wrapping_mul(PRIME);
    }
    hash
}

fn entry_path(dir: &Path, key: u64) -> PathBuf {
    dir.join(format!("{key:016x}.seprep"))
}

/// Relit une image préparée, ou `None` (absente, abîmée, illisible).
fn read_entry(path: &Path) -> Option<ImageData> {
    let bytes = std::fs::read(path).ok()?;
    let header = bytes.get(..16)?;
    if &header[..8] != MAGIC {
        return None;
    }
    let width = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(header[12..16].try_into().ok()?);
    let expected = width as usize * height as usize * 4;
    let rgba = zstd::bulk::decompress(bytes.get(16..)?, expected).ok()?;
    ImageData::from_rgba(width, height, rgba).ok()
}

/// Écrit une image préparée (au mieux : fichier temporaire puis renommage).
fn write_entry(dir: &Path, path: &Path, image: &ImageData) {
    let Ok(packed) = zstd::bulk::compress(image.rgba(), ZSTD_LEVEL) else {
        return;
    };
    let mut out = Vec::with_capacity(16 + packed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&image.width().to_le_bytes());
    out.extend_from_slice(&image.height().to_le_bytes());
    out.extend_from_slice(&packed);
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, &out).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Décode un PNG en passant par le cache des assets préparés s'il est actif.
///
/// # Errors
/// Voir [`ImageData::from_png_bytes`].
pub fn decode_png_prepared(bytes: &[u8], origin: &str) -> Result<ImageData, RenderError> {
    let dir = match prepared_cache_dir() {
        Some(dir) if bytes.len() >= PREPARED_MIN_BYTES => dir,
        _ => return ImageData::decode_png(bytes, origin),
    };
    let path = entry_path(&dir, content_key(bytes));
    if let Some(image) = read_entry(&path) {
        return Ok(image);
    }
    let image = ImageData::decode_png(bytes, origin)?;
    write_entry(&dir, &path, &image);
    Ok(image)
}

/// Bilan du cache des assets préparés.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct PreparedCacheStats {
    /// Entrées présentes.
    pub entries: u64,
    /// Taille totale, en octets.
    pub bytes: u64,
}

/// Compte les entrées du cache dans `dir`.
#[must_use]
pub fn prepared_cache_stats(dir: &Path) -> PreparedCacheStats {
    let mut stats = PreparedCacheStats::default();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.path().extension().is_some_and(|e| e == "seprep") {
                stats.entries += 1;
                stats.bytes += entry.metadata().map_or(0, |m| m.len());
            }
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noisy_png(size: u32) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((size * size * 4) as usize);
        let mut x: u32 = 12345;
        for _ in 0..size * size {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            rgba.extend_from_slice(&[(x & 0xff) as u8, (x >> 8) as u8, 128, 255]);
        }
        let mut out = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        image::ImageEncoder::write_image(
            encoder,
            &rgba,
            size,
            size,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        out
    }

    #[test]
    fn key_depends_on_content_and_length() {
        assert_ne!(content_key(b"abc"), content_key(b"abd"));
        assert_ne!(content_key(&[0; 8]), content_key(&[0; 16]));
        assert_eq!(content_key(b"identique"), content_key(b"identique"));
    }

    #[test]
    fn second_decode_comes_from_cache_and_is_identical() {
        let dir = std::env::temp_dir().join(format!("se_prepared_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let png = noisy_png(128);
        assert!(png.len() >= PREPARED_MIN_BYTES);
        let reference = ImageData::from_png_bytes(&png, "ref").unwrap();
        let path = entry_path(&dir, content_key(&png));
        assert!(read_entry(&path).is_none());
        write_entry(&dir, &path, &reference);
        let cached = read_entry(&path).unwrap();
        assert_eq!(cached, reference);
        assert_eq!(prepared_cache_stats(&dir).entries, 1);
        // Fichier abîmé : ignoré.
        std::fs::write(&path, b"SEPREP01abc").unwrap();
        assert!(read_entry(&path).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
