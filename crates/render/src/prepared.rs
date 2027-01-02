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
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{ImageData, RenderError};

/// Taille minimale (octets du PNG) pour passer par le cache.
pub const PREPARED_MIN_BYTES: usize = 16 * 1024;

/// En-tête des fichiers du cache (format interne, version 2 : taille, empreinte, pixels). Une
/// entrée d'une autre version est ignorée, puis remplacée.
const MAGIC: &[u8; 8] = b"SEPREP02";
const HEADER: usize = 24;

/// Niveau zstd des pixels : le plus rapide à relire.
const ZSTD_LEVEL: i32 = 1;

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Active (`Some(dossier)`) ou coupe (`None`) le cache des assets préparés. Il reste sous 3 Go :
/// ce qui n'a pas servi depuis le plus longtemps est retiré, sur un autre fil.
pub fn set_prepared_cache_dir(dir: Option<PathBuf>) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(dir) = dir.clone() {
        // Sans fil disponible, le ménage attend le prochain lancement.
        let _ = std::thread::Builder::new()
            .name("cache".to_owned())
            .spawn(move || sweep(&dir, MOST_BYTES));
    }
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

/// Empreinte d'une entrée : ses dimensions et ses pixels compressés.
fn seal(size: &[u8], packed: &[u8]) -> [u8; 8] {
    (content_key(size).rotate_left(1) ^ content_key(packed)).to_le_bytes()
}

/// Relit une image préparée, ou `None` (absente, abîmée, illisible).
fn read_entry(path: &Path) -> Option<ImageData> {
    let bytes = std::fs::read(path).ok()?;
    let (header, packed) = bytes.split_at_checked(HEADER)?;
    // Un octet abîmé changerait les pixels sans un mot, ou réclamerait toute la mémoire.
    if &header[..8] != MAGIC || header[16..24] != seal(&header[8..16], packed) {
        return None;
    }
    let width = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(header[12..16].try_into().ok()?);
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    let rgba = zstd::bulk::decompress(packed, expected).ok()?;
    ImageData::from_rgba(width, height, rgba).ok()
}

/// Écrit une image préparée.
fn write_entry(dir: &Path, path: &Path, image: &ImageData) {
    let Ok(packed) = zstd::bulk::compress(image.rgba(), ZSTD_LEVEL) else {
        return;
    };
    let mut out = Vec::with_capacity(HEADER + packed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&image.width().to_le_bytes());
    out.extend_from_slice(&image.height().to_le_bytes());
    let seal = seal(&out[8..16], &packed);
    out.extend_from_slice(&seal);
    out.extend_from_slice(&packed);
    write_file(dir, path, &out);
}

/// Écrit un fichier du cache (au mieux : fichier temporaire puis renommage).
fn write_file(dir: &Path, path: &Path, out: &[u8]) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // Deux fils peuvent préparer la même image en même temps : chacun son brouillon.
    static DRAFT: AtomicU64 = AtomicU64::new(0);
    let draft = DRAFT.fetch_add(1, Ordering::Relaxed);
    // Une page web n'a pas de numéro de programme.
    #[cfg(target_arch = "wasm32")]
    let process = 0;
    #[cfg(not(target_arch = "wasm32"))]
    let process = std::process::id();
    let tmp = path.with_extension(format!("tmp{process}-{draft}"));
    // Disque plein ou fichier occupé : le brouillon ne reste pas.
    if std::fs::write(&tmp, out)
        .and_then(|()| std::fs::rename(&tmp, path))
        .is_err()
    {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// En-tête des calculs gardés ([`write_blob`]) : marque, taille dépliée, empreinte.
const BLOB_MAGIC: &[u8; 8] = b"SEBLOB01";

/// Calcul gardé sous `name`, ou `None` (absent, abîmé, illisible).
pub(crate) fn read_blob(dir: &Path, name: &str) -> Option<Vec<u8>> {
    let path = dir.join(name);
    let bytes = std::fs::read(&path).ok()?;
    let (header, packed) = bytes.split_at_checked(HEADER)?;
    if &header[..8] != BLOB_MAGIC || header[16..24] != seal(&header[8..16], packed) {
        return None;
    }
    let size = usize::try_from(u64::from_le_bytes(header[8..16].try_into().ok()?)).ok()?;
    keep_alive(&path);
    if packed.len() == size {
        return Some(packed.to_vec());
    }
    let raw = zstd::bulk::decompress(packed, size).ok()?;
    (raw.len() == size).then_some(raw)
}

/// Garde un calcul sous `name`, compressé s'il y gagne au moins un cinquième : sinon, le déplier
/// coûterait plus que lire les octets en trop.
pub(crate) fn write_blob(dir: &Path, name: &str, raw: &[u8]) {
    let packed = match zstd::bulk::compress(raw, ZSTD_LEVEL) {
        Ok(packed) if packed.len() < raw.len() / 5 * 4 => std::borrow::Cow::Owned(packed),
        _ => std::borrow::Cow::Borrowed(raw),
    };
    let mut out = Vec::with_capacity(HEADER + packed.len());
    out.extend_from_slice(BLOB_MAGIC);
    out.extend_from_slice(&(raw.len() as u64).to_le_bytes());
    let seal = seal(&out[8..16], &packed);
    out.extend_from_slice(&seal);
    out.extend_from_slice(&packed);
    write_file(dir, &dir.join(name), &out);
}

/// Place que le cache peut prendre sur le disque.
#[cfg(not(target_arch = "wasm32"))]
const MOST_BYTES: u64 = 3 << 30;
/// La date d'un fichier relu n'est remise à jour qu'après ce délai : une écriture par jour.
const FRESH: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// Note qu'un fichier sert encore : le ménage retire les plus anciens.
fn keep_alive(path: &Path) {
    let old = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|date| date.elapsed().is_ok_and(|age| age > FRESH));
    if old && let Ok(file) = std::fs::File::options().append(true).open(path) {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}

/// Retire les entrées qui n'ont pas servi depuis le plus longtemps, jusqu'à tenir dans `most`
/// octets. Renvoie le nombre de fichiers retirés.
#[cfg(not(target_arch = "wasm32"))]
fn sweep(dir: &Path, most: u64) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut files: Vec<_> = (entries.flatten())
        .filter(|e| {
            ENTRIES
                .iter()
                .any(|x| e.path().extension() == Some(x.as_ref()))
        })
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    let mut removed = 0;
    for (_, size, path) in files {
        if total <= most {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
            removed += 1;
        }
    }
    removed
}

/// Extensions des fichiers du cache : images dépliées, modèles préparés, images compressées.
const ENTRIES: [&str; 3] = ["seprep", "semodel", "seblocks"];

/// Empreinte 128 bits d'un contenu, mot par mot : une collision montrerait le modèle d'un autre.
/// Quatre suites indépendantes, pour lire plusieurs gigaoctets par seconde.
pub(crate) struct Digest {
    lanes: [u64; 4],
    length: u64,
}

impl Digest {
    pub(crate) const fn new(version: u32) -> Self {
        Self {
            lanes: [
                0x9e37_79b9_7f4a_7c15 ^ version as u64,
                0xbf58_476d_1ce4_e5b9,
                0x94d0_49bb_1331_11eb,
                0xd6e8_feb8_6659_fd93,
            ],
            length: 0,
        }
    }

    fn mix(lane: &mut u64, word: [u8; 8]) {
        let mixed = (*lane ^ u64::from_le_bytes(word)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        *lane = mixed ^ (mixed >> 32);
    }

    /// Ajoute `bytes`, longueur comprise.
    pub(crate) fn add(&mut self, bytes: &[u8]) {
        let (blocks, rest) = bytes.as_chunks::<32>();
        for block in blocks {
            for (lane, word) in self.lanes.iter_mut().zip(block.as_chunks::<8>().0) {
                Self::mix(lane, *word);
            }
        }
        for (i, part) in rest.chunks(8).enumerate() {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            Self::mix(&mut self.lanes[i], word);
        }
        self.length = self.length.wrapping_add(bytes.len() as u64);
        Self::mix(&mut self.lanes[3], self.length.to_le_bytes());
    }

    pub(crate) fn finish(mut self) -> u128 {
        for round in 0..8 {
            let word = self.lanes[(round + 1) % 4].rotate_left(23).to_le_bytes();
            Self::mix(&mut self.lanes[round % 4], word);
        }
        u128::from(self.lanes[0] ^ self.lanes[2]) << 64 | u128::from(self.lanes[1] ^ self.lanes[3])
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
        keep_alive(&path);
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
            if entry
                .path()
                .extension()
                .is_some_and(|e| ENTRIES.iter().any(|x| e == *x))
            {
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
    fn digest_depends_on_every_byte_and_on_the_cuts() {
        let of = |parts: &[&[u8]]| {
            let mut digest = Digest::new(1);
            for part in parts {
                digest.add(part);
            }
            digest.finish()
        };
        let base: Vec<u8> = (0..100).collect();
        let whole = of(&[&base]);
        assert_eq!(whole, of(&[&base]));
        for at in 0..base.len() {
            let mut other = base.clone();
            other[at] ^= 1;
            assert_ne!(whole, of(&[&other]), "octet {at}");
        }
        assert_ne!(whole, of(&[&base[..40], &base[40..]]));
        assert_ne!(of(&[&[0; 8]]), of(&[&[0; 7]]));
        assert_ne!(whole, {
            let mut digest = Digest::new(2);
            digest.add(&base);
            digest.finish()
        });
    }

    #[test]
    fn the_cache_keeps_what_was_used_last() {
        let dir = std::env::temp_dir().join(format!("se_prepared_sweep_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let now = std::time::SystemTime::now();
        for day in 0..4 {
            let name = format!("{day}.semodel");
            write_blob(&dir, &name, &[day; 5000]);
            let file = std::fs::File::options()
                .append(true)
                .open(dir.join(name))
                .unwrap();
            file.set_modified(now - FRESH * 2 * u32::from(day + 1))
                .unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "à garder").unwrap();
        // Le plus ancien vient de servir.
        assert_eq!(read_blob(&dir, "3.semodel").unwrap(), [3; 5000]);
        let size = std::fs::metadata(dir.join("0.semodel")).unwrap().len();
        assert_eq!(sweep(&dir, size * 2), 2);
        let left = |name: &str| dir.join(name).exists();
        assert!(left("0.semodel") && left("3.semodel") && left("notes.txt"));
        assert!(!left("1.semodel") && !left("2.semodel"));
        let _ = std::fs::remove_dir_all(&dir);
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
        let good = std::fs::read(&path).unwrap();
        for at in (0..HEADER + 64).chain([good.len() / 2, good.len() - 1]) {
            let mut bad = good.clone();
            bad[at] ^= 0x40;
            std::fs::write(&path, &bad).unwrap();
            assert!(read_entry(&path).is_none(), "octet {at}");
        }
        std::fs::write(&path, b"SEPREP02abc").unwrap();
        assert!(read_entry(&path).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
