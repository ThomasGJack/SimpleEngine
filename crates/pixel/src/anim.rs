//! Animations d'une spritesheet (`.seanim`, JSON) et export depuis un [`SpriteDoc`].
//!
//! ```json
//! {
//!   "version": 1, "image": "sprites/piece.png", "frame_size": [32, 32],
//!   "frames": [{"rect": [0, 0, 32, 32], "duration_ms": 100}, "…"],
//!   "clips": [{"name": "idle", "from": 0, "to": 3, "looping": true}]
//! }
//! ```
//!
//! L'export produit une bande horizontale (`frames` côte à côte) et son `.seanim`. Le jeu
//! affiche une frame avec le champ `region` du composant `Sprite`, mis à jour par le
//! composant [`crate::SpriteAnimation`].

use serde::{Deserialize, Serialize};

use crate::{Canvas, Clip, PixelError, SpriteDoc};

/// Version du format `.seanim`.
pub const ANIM_VERSION: u32 = 1;
/// Extension des animations.
pub const ANIM_EXTENSION: &str = "seanim";

/// Une frame de la spritesheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimFrame {
    /// Rectangle `[x, y, largeur, hauteur]` en pixels, origine en haut à gauche.
    pub rect: [u32; 4],
    /// Durée d'affichage en millisecondes.
    pub duration_ms: u32,
}

/// Contenu d'un `.seanim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimSheet {
    /// Version du format.
    pub version: u32,
    /// Image de la spritesheet, relative au dossier d'assets.
    pub image: String,
    /// Taille d'une frame en pixels.
    pub frame_size: [u32; 2],
    /// Frames, dans l'ordre.
    pub frames: Vec<AnimFrame>,
    /// Clips ; aucun = un clip implicite « default » sur toutes les frames, en boucle.
    #[serde(default)]
    pub clips: Vec<Clip>,
}

impl AnimSheet {
    /// Lit un `.seanim`.
    ///
    /// # Errors
    /// [`PixelError::BadFile`] (JSON, version, clip hors limites, aucune frame).
    pub fn from_json(text: &str, file: &str) -> Result<Self, PixelError> {
        let text = text.trim_start_matches('\u{feff}');
        let bad = |reason: String| PixelError::BadFile {
            file: file.to_owned(),
            reason,
        };
        let sheet: Self = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        if sheet.version != ANIM_VERSION {
            return Err(bad(format!(
                "version {} non prise en charge (attendue : {ANIM_VERSION})",
                sheet.version
            )));
        }
        if sheet.frames.is_empty() {
            return Err(bad("aucune frame".to_owned()));
        }
        let count = sheet.frames.len();
        for clip in &sheet.clips {
            if clip.from > clip.to || clip.to >= count {
                return Err(bad(format!(
                    "clip « {} » : frames {} à {} invalides ({count} frames)",
                    clip.name, clip.from, clip.to
                )));
            }
        }
        Ok(sheet)
    }

    /// JSON lisible.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// Clip nommé ; `None` → le premier clip, ou toutes les frames en boucle.
    ///
    /// # Errors
    /// Nom inconnu (le message liste les clips existants).
    pub fn clip(&self, name: Option<&str>) -> Result<Clip, String> {
        let all = || Clip {
            name: "default".to_owned(),
            from: 0,
            to: self.frames.len().saturating_sub(1),
            looping: true,
        };
        match name {
            None => Ok(self.clips.first().cloned().unwrap_or_else(all)),
            Some(n) => match self.clips.iter().find(|c| c.name == n) {
                Some(c) => Ok(c.clone()),
                None if n == "default" && self.clips.is_empty() => Ok(all()),
                None => Err(format!(
                    "clip « {n} » introuvable ; clips : {}",
                    if self.clips.is_empty() {
                        "default (implicite)".to_owned()
                    } else {
                        self.clips
                            .iter()
                            .map(|c| c.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                )),
            },
        }
    }

    /// Durée d'un tour de `clip` (s).
    #[must_use]
    pub fn seconds(&self, clip: &Clip) -> f64 {
        let last = self.frames.len().saturating_sub(1);
        let frames = self.frames.get(clip.from.min(last)..=clip.to.min(last));
        let ms: u64 = frames
            .unwrap_or_default()
            .iter()
            .map(|f| u64::from(f.duration_ms.max(1)))
            .sum();
        ms as f64 / 1000.0
    }

    /// Frame affichée au temps `time` (secondes) dans `clip`.
    #[must_use]
    pub fn frame_at(&self, clip: &Clip, time: f64) -> usize {
        let frames =
            &self.frames[clip.from.min(self.frames.len() - 1)..=clip.to.min(self.frames.len() - 1)];
        let total: u64 = frames.iter().map(|f| u64::from(f.duration_ms.max(1))).sum();
        if total == 0 {
            return clip.from;
        }
        let mut ms = (time.max(0.0) * 1000.0) as u64;
        if clip.looping {
            ms %= total;
        } else if ms >= total {
            return clip.to;
        }
        for (i, f) in frames.iter().enumerate() {
            let d = u64::from(f.duration_ms.max(1));
            if ms < d {
                return clip.from + i;
            }
            ms -= d;
        }
        clip.to
    }
}

/// Résultat d'un export : la spritesheet et son animation.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    /// Bande horizontale de toutes les frames.
    pub sheet: Canvas,
    /// Description des frames et des clips.
    pub anim: AnimSheet,
}

/// Exporte un sprite en spritesheet horizontale. `image` est le chemin du PNG tel que le jeu
/// le référencera (relatif au dossier d'assets).
///
/// # Errors
/// Spritesheet trop large (plus de 16 384 pixels).
pub fn export_sheet(doc: &SpriteDoc, image: &str) -> Result<Export, PixelError> {
    let (w, h) = (doc.width(), doc.height());
    let count = u32::try_from(doc.frames.len()).unwrap_or(u32::MAX);
    let total = w.saturating_mul(count);
    if total > 16_384 {
        return Err(PixelError::BadArgument(format!(
            "spritesheet de {total} pixels de large : 16384 au plus (réduisez le nombre de frames)"
        )));
    }
    let mut sheet = Canvas::new(total, h);
    let mut frames = Vec::with_capacity(doc.frames.len());
    for (i, frame) in doc.frames.iter().enumerate() {
        let x = w * u32::try_from(i).unwrap_or(0);
        sheet.copy_from(&doc.flatten(i)?, x as i32, 0);
        frames.push(AnimFrame {
            rect: [x, 0, w, h],
            duration_ms: frame.duration_ms,
        });
    }
    Ok(Export {
        sheet,
        anim: AnimSheet {
            version: ANIM_VERSION,
            image: image.to_owned(),
            frame_size: [w, h],
            frames,
            clips: doc.clips.clone(),
        },
    })
}

/// Couleur d'un damier (fond des aperçus, pour voir la transparence).
fn checker(x: u32, y: u32, cell: u32) -> crate::Rgba {
    if ((x / cell) + (y / cell)).is_multiple_of(2) {
        crate::Rgba::rgb(58, 60, 66)
    } else {
        crate::Rgba::rgb(44, 46, 51)
    }
}

/// Aperçu : frames côte à côte (ou une seule), agrandies `scale` fois, sur un damier, avec un
/// pixel d'écart entre les frames. `onion` superpose en transparence les frames voisines
/// (pelure d'oignon) à chaque frame.
///
/// # Errors
/// Frame introuvable.
pub fn preview(
    doc: &SpriteDoc,
    frame: Option<usize>,
    scale: u32,
    onion: bool,
) -> Result<Canvas, PixelError> {
    let indices: Vec<usize> = match frame {
        Some(f) => {
            doc.check_frame(f)?;
            vec![f]
        }
        None => (0..doc.frames.len()).collect(),
    };
    let scale = scale.clamp(1, 32);
    let (fw, fh) = (doc.width() * scale, doc.height() * scale);
    let gap = scale.max(2);
    let n = u32::try_from(indices.len()).unwrap_or(1);
    let mut out = Canvas::new(fw * n + gap * (n - 1), fh);
    for (slot, &f) in indices.iter().enumerate() {
        let x0 = (fw + gap) * u32::try_from(slot).unwrap_or(0);
        let mut bg = Canvas::new(fw, fh);
        for y in 0..fh {
            for x in 0..fw {
                bg.set(x as i32, y as i32, checker(x, y, (scale * 2).max(4)));
            }
        }
        let image = if onion {
            onion_skin(doc, f, 1, 1)?
        } else {
            doc.flatten(f)?
        };
        bg.blend_from(&image.scaled(scale), 0, 0, 255);
        out.copy_from(&bg, x0 as i32, 0);
    }
    Ok(out)
}

/// Pelure d'oignon : la frame `frame` par-dessus ses `before` frames précédentes (teintées
/// rouge) et ses `after` suivantes (teintées bleu), en transparence décroissante.
///
/// # Errors
/// Frame introuvable.
pub fn onion_skin(
    doc: &SpriteDoc,
    frame: usize,
    before: usize,
    after: usize,
) -> Result<Canvas, PixelError> {
    doc.check_frame(frame)?;
    let mut out = Canvas::new(doc.width(), doc.height());
    let ghost =
        |index: usize, distance: usize, tint: [u8; 3]| -> Result<(Canvas, u8), PixelError> {
            let img = doc.flatten(index)?;
            let mut tinted = Canvas::new(img.width(), img.height());
            for y in 0..img.height() as i32 {
                for x in 0..img.width() as i32 {
                    if let Some(p) = img.get(x, y).filter(|p| p.alpha() > 0) {
                        let mix = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
                        tinted.set(
                            x,
                            y,
                            crate::Rgba([
                                mix(p.0[0], tint[0]),
                                mix(p.0[1], tint[1]),
                                mix(p.0[2], tint[2]),
                                p.0[3],
                            ]),
                        );
                    }
                }
            }
            let opacity = (110 / distance.max(1)).min(255) as u8;
            Ok((tinted, opacity))
        };
    for d in (1..=before).rev() {
        if let Some(i) = frame.checked_sub(d) {
            let (img, o) = ghost(i, d, [255, 80, 80])?;
            out.blend_from(&img, 0, 0, o);
        }
    }
    for d in (1..=after).rev() {
        let i = frame + d;
        if i < doc.frames.len() {
            let (img, o) = ghost(i, d, [80, 140, 255])?;
            out.blend_from(&img, 0, 0, o);
        }
    }
    out.blend_from(&doc.flatten(frame)?, 0, 0, 255);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Brush, Rgba, Symmetry};

    fn four_frames() -> SpriteDoc {
        let mut doc = SpriteDoc::new(8, 8, 4).unwrap();
        for f in 0..4 {
            Brush::new(doc.cel_mut(f, 0).unwrap(), Rgba::WHITE, Symmetry::default())
                .plot(f as i32 * 2, 0);
            doc.frames[f].duration_ms = 100 * (f as u32 + 1);
        }
        doc
    }

    #[test]
    fn export_strip_and_anim() {
        let doc = four_frames();
        let e = export_sheet(&doc, "sprites/a.png").unwrap();
        assert_eq!((e.sheet.width(), e.sheet.height()), (32, 8));
        assert_eq!(e.sheet.get(8 + 2, 0), Some(Rgba::WHITE));
        assert_eq!(e.anim.frames[3].rect, [24, 0, 8, 8]);
        let back = AnimSheet::from_json(&e.anim.to_json(), "a.seanim").unwrap();
        assert_eq!(back, e.anim);
    }

    #[test]
    fn frame_timing() {
        let doc = four_frames();
        let anim = export_sheet(&doc, "a.png").unwrap().anim;
        let clip = anim.clip(None).unwrap();
        // Durées 100, 200, 300, 400 ms : total 1 s.
        assert_eq!(anim.frame_at(&clip, 0.05), 0);
        assert_eq!(anim.frame_at(&clip, 0.15), 1);
        assert_eq!(anim.frame_at(&clip, 0.35), 2);
        assert_eq!(anim.frame_at(&clip, 0.95), 3);
        assert_eq!(anim.frame_at(&clip, 1.05), 0);
        let once = Clip {
            looping: false,
            ..clip
        };
        assert_eq!(anim.frame_at(&once, 5.0), 3);
        let err = anim.clip(Some("marche")).unwrap_err();
        assert!(err.contains("marche") && err.contains("default"), "{err}");
    }

    #[test]
    fn preview_and_onion() {
        let doc = four_frames();
        let p = preview(&doc, None, 4, false).unwrap();
        assert_eq!(p.height(), 32);
        assert_eq!(p.width(), 32 * 4 + 4 * 3);
        let o = onion_skin(&doc, 1, 1, 1).unwrap();
        assert_eq!(o.get(2, 0), Some(Rgba::WHITE));
        let ghost = o.get(0, 0).unwrap();
        assert!(ghost.alpha() > 0 && ghost.alpha() < 255 && ghost.0[0] > ghost.0[2]);
        let next = o.get(4, 0).unwrap();
        assert!(next.alpha() > 0 && next.0[2] > next.0[0]);
        assert!(preview(&doc, Some(9), 1, false).is_err());
    }
}
