//! Import des fichiers Aseprite (`.ase`, `.aseprite`) via le crate `asefile`.
//!
//! Calques d'image (les groupes et tilemaps sont ignorés), visibilité, opacité, durées des
//! frames et tags (→ clips) sont conservés.

use std::io::Cursor;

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
