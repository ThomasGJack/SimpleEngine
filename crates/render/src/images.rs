//! Images des modèles, plus légères sans que rien ne se voie.
//!
//! - **Une seule fois en mémoire.** Une image portée par cent modèles (l'herbe d'une prairie
//!   découpée en morceaux) est reconnue à l'empreinte de son fichier : une lecture, une copie en
//!   mémoire vive, une texture sur la carte graphique.
//! - **Compressée d'office.** Un jeu exporté contient des images compressées que la carte
//!   graphique lit telles quelles, quatre fois plus légères ; un projet ouvert dans l'éditeur ou
//!   lancé directement n'a que des PNG. Un fil discret compresse chaque image, mesure l'écart
//!   avec l'original et garde le résultat dans le cache des assets préparés. Une image que la
//!   compression abîmerait ([`FAITHFUL_DB`]) garde ses pixels d'origine, et le cache s'en
//!   souvient.
//!
//! La compression ne marche qu'avec le cache ([`crate::set_prepared_cache_dir`]) : sans lui, une
//! capture ou un test montre toujours les pixels d'origine.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use crate::ktx2::{Ktx2Texture, TextureFormat, decode_image, encode_image, read_ktx2, write_ktx2};
use crate::prepared::{Digest, prepared_cache_dir, read_blob, write_blob};
use crate::texture::WeakImage;
use crate::{ImageData, RenderError};

/// Rapport signal sur bruit (dB) qu'une image compressée doit garder, couleur et transparence :
/// 38 dB, c'est un écart moyen de 1,3 %, que l'œil ne trouve pas dans une texture.
pub(crate) const FAITHFUL_DB: f64 = 38.0;
/// Côté en dessous duquel une image n'est pas compressée : elle ne pèse rien.
const SMALLEST: u32 = 64;
/// À augmenter quand l'encodeur ou [`FAITHFUL_DB`] change.
const VERSION: u32 = 1;

/// Façon de compresser une image, selon son rôle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pack {
    /// Couleur, émission, rugosité : quatre canaux.
    Color,
    /// Relief : les deux canaux que lisent les shaders.
    Normal,
}

impl Pack {
    const fn format(self) -> TextureFormat {
        match self {
            Self::Color => TextureFormat::Bc7Srgb,
            Self::Normal => TextureFormat::Bc5Unorm,
        }
    }

    fn entry(self, source: u128) -> String {
        let kind = match self {
            Self::Color => "couleur",
            Self::Normal => "relief",
        };
        format!("{source:032x}-{kind}{VERSION}.seblocks")
    }
}

/// Images en mémoire, par fichier d'origine et façon de les compresser.
type Known = HashMap<(u128, Option<u8>), WeakImage>;

static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);

/// Images compressées depuis le démarrage : un moteur de rendu qui voit ce compte changer
/// échange les siennes.
static LIGHTENED: AtomicU64 = AtomicU64::new(0);

/// Compte des images compressées en cours de jeu.
pub(crate) fn lightened() -> u64 {
    LIGHTENED.load(Ordering::Acquire)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lit l'image `bytes` (PNG, JPEG ou KTX2) d'un modèle. `pack` : son rôle, `None` si ses pixels
/// vont être relus ou si elle en a plusieurs.
///
/// # Errors
/// Image illisible.
pub(crate) fn read(
    bytes: &[u8],
    origin: &str,
    pack: Option<Pack>,
) -> Result<ImageData, RenderError> {
    let mut digest = Digest::new(0);
    digest.add(bytes);
    let source = digest.finish();
    let key = (source, pack.map(|p| p as u8));
    if let Some(image) = lock(&KNOWN).get(&key).and_then(WeakImage::upgrade) {
        return Ok(image);
    }
    let image = if bytes.starts_with(&crate::ktx2::KTX2_IDENTIFIER) {
        ImageData::from_ktx2_bytes(bytes, origin)?.from_source(source)
    } else {
        from_pixels(bytes, origin, pack, source)?
    };
    Ok(share(key, image))
}

/// Une autre lecture a pu finir avant : la première image gagne.
fn share(key: (u128, Option<u8>), image: ImageData) -> ImageData {
    let mut known = lock(&KNOWN);
    if let Some(first) = known.get(&key).and_then(WeakImage::upgrade) {
        return first;
    }
    if known.len() == known.capacity() {
        known.retain(|_, image| image.alive());
    }
    known.insert(key, WeakImage::new(&image));
    image
}

fn from_pixels(
    bytes: &[u8],
    origin: &str,
    pack: Option<Pack>,
    source: u128,
) -> Result<ImageData, RenderError> {
    let wanted = pack.filter(|_| COMPRESSES).zip(prepared_cache_dir());
    let Some((pack, dir)) = wanted else {
        return Ok(ImageData::from_png_bytes(bytes, origin)?.from_source(source));
    };
    match stored(&dir, pack, source) {
        Stored::Blocks(image) => Ok(image.from_source(source)),
        Stored::Refused => Ok(ImageData::from_png_bytes(bytes, origin)?.from_source(source)),
        Stored::Nothing => {
            let image = ImageData::decode_png(bytes, origin)?.from_source(source);
            if can_pack(&image) {
                later(Job {
                    image: image.clone(),
                    pack,
                    source,
                });
            }
            Ok(image)
        }
    }
}

/// Un PC lit ces formats ; un téléphone et une page web en ont d'autres, choisis par l'export.
const COMPRESSES: bool = cfg!(not(any(
    target_arch = "wasm32",
    target_os = "wasi",
    target_os = "android",
    target_os = "ios"
)));

fn can_pack(image: &ImageData) -> bool {
    let (w, h) = (image.width(), image.height());
    w.min(h) >= SMALLEST && w.is_multiple_of(4) && h.is_multiple_of(4)
}

enum Stored {
    Blocks(ImageData),
    /// Compressée, elle s'éloignait trop de l'original.
    Refused,
    Nothing,
}

fn stored(dir: &Path, pack: Pack, source: u128) -> Stored {
    let Some(raw) = read_blob(dir, &pack.entry(source)) else {
        return Stored::Nothing;
    };
    if raw.is_empty() {
        return Stored::Refused;
    }
    let image = read_ktx2(&raw, "cache").and_then(ImageData::from_ktx2);
    image.map_or(Stored::Nothing, Stored::Blocks)
}

struct Job {
    image: ImageData,
    pack: Pack,
    source: u128,
}

static JOBS: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());
static WORKING: AtomicBool = AtomicBool::new(false);

/// Met une image en attente de compression : un seul fil, pour ne pas gêner le jeu.
fn later(job: Job) {
    lock(&JOBS).push_back(job);
    work();
}

fn work() {
    if WORKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let thread = std::thread::Builder::new()
        .name("images".to_owned())
        .spawn(|| {
            // Un encodeur qui panique ne doit pas arrêter les images suivantes.
            while let Some(job) = take() {
                let _ = std::panic::catch_unwind(|| finish(&job));
            }
            WORKING.store(false, Ordering::Release);
            // Une image arrivée entre les deux lignes relance un fil.
            if !lock(&JOBS).is_empty() {
                work();
            }
        });
    if thread.is_err() {
        WORKING.store(false, Ordering::Release);
    }
}

fn take() -> Option<Job> {
    lock(&JOBS).pop_front()
}

/// Images qui attendent d'être compressées.
#[must_use]
pub fn images_to_lighten() -> usize {
    lock(&JOBS).len() + usize::from(WORKING.load(Ordering::Acquire))
}

fn finish(job: &Job) {
    let Some(dir) = prepared_cache_dir() else {
        return;
    };
    // Le résumé vient toujours des pixels d'origine.
    job.image.summary();
    let name = job.pack.entry(job.source);
    let Some(texture) = compress(&job.image, job.pack) else {
        write_blob(&dir, &name, &[]);
        return;
    };
    let Ok(file) = write_ktx2(&texture, false) else {
        return;
    };
    write_blob(&dir, &name, &file);
    if let Ok(light) = ImageData::from_ktx2(texture) {
        job.image.announce(&light);
        LIGHTENED.fetch_add(1, Ordering::AcqRel);
    }
}

/// Version compressée de l'image, `None` si elle s'éloigne trop de l'original.
fn compress(image: &ImageData, pack: Pack) -> Option<Ktx2Texture> {
    let format = pack.format();
    let (width, height) = (image.width(), image.height());
    // Un seul cœur : le jeu tourne à côté.
    let encode = |image: &ImageData| {
        let size = (image.width(), image.height());
        crate::blocks::alone(|| encode_image(format, size.0, size.1, image.rgba())).ok()
    };
    let first = encode(image)?;
    let back = decode_image(format, width, height, &first).ok()?;
    if fidelity(image.rgba(), &back, pack) < FAITHFUL_DB {
        return None;
    }
    let mut levels = vec![first];
    // Jusqu'à un bloc : au loin, une image sans ses petites versions scintille.
    let mut last = crate::half_image(image);
    while let Some(level) =
        last.filter(|l| l.width().is_multiple_of(4) && l.height().is_multiple_of(4))
    {
        levels.push(encode(&level)?);
        last = crate::half_image(&level);
    }
    Some(Ktx2Texture {
        width,
        height,
        format,
        levels,
    })
}

/// Fidélité (dB) des canaux qui servent : le pire de la couleur et de la transparence, ou des
/// deux canaux d'un relief. La couleur d'un pixel compte selon son opacité.
fn fidelity(a: &[u8], b: &[u8], pack: Pack) -> f64 {
    let (mut color, mut alpha, mut weight) = (0.0_f64, 0_u64, 0.0_f64);
    let used = if pack == Pack::Normal { 2 } else { 3 };
    let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
    for (p, q) in a.iter().zip(b) {
        let square = |k: usize| u64::from(p[k].abs_diff(q[k])).pow(2);
        let opacity = if used == 2 {
            1.0
        } else {
            f64::from(p[3]) / 255.0
        };
        color += (0..used).map(square).sum::<u64>() as f64 * opacity;
        weight += opacity;
        if used == 3 {
            alpha += square(3);
        }
    }
    let db = |mean: f64| 10.0 * (255.0 * 255.0 / mean.max(1e-9)).log10();
    db(color / (weight * used as f64).max(1.0)).min(db(alpha as f64 / a.len().max(1) as f64))
}
