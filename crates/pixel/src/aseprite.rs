//! Import des fichiers Aseprite (`.ase`, `.aseprite`) via le crate `asefile`.
//!
//! Calques d'image (les groupes et tilemaps sont ignorés), visibilité, opacité, durées des
//! frames et tags (→ clips) sont conservés.

use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use asefile::{AsepriteFile, LayerType};

use crate::{Canvas, Clip, Frame, Layer, PixelError, SpriteDoc};

/// Convertit un fichier Aseprite en [`SpriteDoc`].
///
/// # Errors
/// [`PixelError::BadFile`] : fichier illisible, sans calque d'image, ou trop grand.
pub fn import_aseprite(bytes: &[u8], file: &str) -> Result<SpriteDoc, PixelError> {
    let bad = |reason: String| PixelError::BadFile {
        file: file.to_owned(),
        reason,
    };
    // `asefile` s'arrête net sur certains fichiers abîmés.
    catch_unwind(AssertUnwindSafe(|| read(bytes, &bad)))
        .unwrap_or_else(|_| Err(bad("contenu abîmé".to_owned())))
}

/// Pixels d'un calque ou d'un jeu de tuiles au plus (4096 × 4096).
const MAX_PIXELS: u64 = 1 << 24;

/// Vérifie les tailles annoncées avant de lire : `asefile` réserve la mémoire d'après elles, et
/// un en-tête abîmé en demande 17 Go. Une structure illisible est laissée à `asefile`, qui sait
/// la décrire.
fn check_sizes(bytes: &[u8]) -> Result<(), String> {
    let word = |at: usize| -> Option<u64> {
        let b = bytes.get(at..at + 2)?;
        Some(u64::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let long = |at: usize| Some(word(at)? | word(at + 2)? << 16);
    let too_big = |what: &str, pixels: u64| {
        if pixels > MAX_PIXELS {
            return Err(format!(
                "{what} de {pixels} pixels ({MAX_PIXELS} au plus) : fichier abîmé"
            ));
        }
        Ok(())
    };
    let mut frame = 128;
    while let (Some(size), Some(old), Some(new)) = (long(frame), word(frame + 6), long(frame + 12))
    {
        let mut chunk = frame + 16;
        for _ in 0..if new == 0 { old } else { new } {
            let (Some(length), Some(kind)) = (long(chunk), word(chunk + 4)) else {
                break;
            };
            if length < 6 || length > (bytes.len() - chunk) as u64 {
                return Err("un bloc dépasse la fin du fichier".to_owned());
            }
            let data = chunk + 6;
            match kind {
                0x2005 => {
                    if let (Some(w), Some(h)) = (word(data + 16), word(data + 18)) {
                        too_big("calque", w * h)?;
                    }
                }
                0x2023 => {
                    if let (Some(count), Some(w), Some(h)) =
                        (long(data + 8), word(data + 12), word(data + 14))
                    {
                        too_big("jeu de tuiles", count.saturating_mul(w * h))?;
                    }
                }
                _ => {}
            }
            chunk += length as usize;
        }
        if size < 16 {
            break;
        }
        // `asefile` lit la suite là où finit le dernier bloc.
        frame = chunk;
    }
    Ok(())
}

fn read(bytes: &[u8], bad: &dyn Fn(String) -> PixelError) -> Result<SpriteDoc, PixelError> {
    check_sizes(bytes).map_err(bad)?;
    let ase = AsepriteFile::read(Cursor::new(bytes))
        .map_err(|e| bad(format!("lecture Aseprite impossible : {e}")))?;
    let (w, h) = (
        u32::try_from(ase.width()).unwrap_or(u32::MAX),
        u32::try_from(ase.height()).unwrap_or(u32::MAX),
    );
    let frames = ase.num_frames() as usize;
    let mut doc = SpriteDoc::new(w, h, frames.max(1)).map_err(|e| bad(e.to_string()))?;
    let image_layers: Vec<_> = ase
        .layers()
        .filter(|l| matches!(l.layer_type(), LayerType::Image))
        .collect();
    if image_layers.is_empty() {
        return Err(bad("aucun calque d'image".to_owned()));
    }
    doc.layers = image_layers
        .iter()
        .map(|l| Layer {
            name: l.name().to_owned(),
            visible: l.is_visible(),
            opacity: l.opacity(),
        })
        .collect();
    doc.frames = Vec::with_capacity(frames);
    for f in 0..ase.num_frames() {
        let mut cels = Vec::with_capacity(image_layers.len());
        for layer in &image_layers {
            let img = ase.cel(f, layer.id()).image();
            // `asefile` applique déjà l'opacité du calque aux pixels ; on la retire pour ne
            // pas l'appliquer deux fois (elle reste dans `Layer::opacity`).
            let opacity = u32::from(layer.opacity().max(1));
            let mut rgba = img.as_raw().clone();
            if opacity < 255 {
                for px in rgba.as_chunks_mut::<4>().0 {
                    px[3] = u8::try_from((u32::from(px[3]) * 255).div_ceil(opacity).min(255))
                        .unwrap_or(255);
                }
            }
            cels.push(
                Canvas::from_rgba(img.width(), img.height(), &rgba)
                    .map_err(|e| bad(e.to_string()))?,
            );
        }
        doc.frames.push(Frame {
            duration_ms: ase.frame(f).duration().max(1),
            cels,
        });
    }
    for t in 0..ase.num_tags() {
        let tag = ase.tag(t);
        let clip = Clip {
            name: tag.name().to_owned(),
            from: tag.from_frame() as usize,
            to: tag.to_frame() as usize,
            looping: true,
        };
        doc.set_clip(clip).map_err(|e| bad(e.to_string()))?;
    }
    Ok(doc)
}
