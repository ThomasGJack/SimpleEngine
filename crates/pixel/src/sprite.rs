//! Sprite pixel art éditable (`.sesprite`, JSON) : calques, frames, durées, clips.
//!
//! Les pixels sont écrits en texte pour rester lisibles et modifiables par une IA : une table
//! de couleurs (`colors`, l'indice 0 est toujours transparent) puis, pour chaque cel, une
//! chaîne par ligne où chaque pixel est un caractère (`.` = transparent, puis `0-9a-zA-Z+`).
//! Au-delà de 64 couleurs, chaque pixel prend 2 caractères (`chars_per_pixel`).
//!
//! ```json
//! {
//!   "version": 1, "width": 4, "height": 2, "chars_per_pixel": 1,
//!   "colors": ["#00000000", "#000000", "#f08a3c"],
//!   "layers": [{"name": "calque 1", "visible": true, "opacity": 255}],
//!   "frames": [{"duration_ms": 100, "cels": [[".00.", "0110"]]}],
//!   "clips": [{"name": "idle", "from": 0, "to": 0, "looping": true}]
//! }
//! ```

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::canvas::check_size;
use crate::{Canvas, PixelError, Rgba};

/// Version du format `.sesprite`.
pub const SPRITE_VERSION: u32 = 1;
/// Extension des sprites éditables.
pub const SPRITE_EXTENSION: &str = "sesprite";
/// Durée d'une frame par défaut (10 images par seconde).
pub const DEFAULT_FRAME_MS: u32 = 100;
/// Caractères d'un pixel, dans l'ordre des indices de couleur.
pub const PIXEL_ALPHABET: &str = ".0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ+";

/// Calque : nom, visibilité, opacité.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// Nom affiché.
    pub name: String,
    /// Visible dans l'export et l'aperçu.
    #[serde(default = "yes")]
    pub visible: bool,
    /// Opacité 0–255.
    #[serde(default = "opaque")]
    pub opacity: u8,
}

fn yes() -> bool {
    true
}
fn opaque() -> u8 {
    255
}

/// Suite de frames nommée (une animation : « idle », « marche »…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// Nom.
    pub name: String,
    /// Première frame (comprise).
    pub from: usize,
    /// Dernière frame (comprise).
    pub to: usize,
    /// Boucle (sinon s'arrête sur la dernière frame).
    #[serde(default = "yes")]
    pub looping: bool,
}

/// Une frame : sa durée et une image par calque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Durée d'affichage en millisecondes.
    pub duration_ms: u32,
    /// Une image par calque, dans l'ordre des calques (0 = fond).
    pub cels: Vec<Canvas>,
}

/// Sprite éditable en mémoire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteDoc {
    width: u32,
    height: u32,
    /// Calques, du fond vers le dessus.
    pub layers: Vec<Layer>,
    /// Frames, dans l'ordre de l'animation.
    pub frames: Vec<Frame>,
    /// Clips d'animation.
    pub clips: Vec<Clip>,
    /// Palette associée (chemin relatif au dossier d'assets), facultative.
    pub palette: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameFile {
    duration_ms: u32,
    cels: Vec<Vec<String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpriteFile {
    version: u32,
    width: u32,
    height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    palette: Option<String>,
    chars_per_pixel: usize,
    colors: Vec<Rgba>,
    layers: Vec<Layer>,
    frames: Vec<FrameFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    clips: Vec<Clip>,
}

fn encode_index(mut index: usize, chars: usize, alphabet: &[char]) -> String {
    let mut out = vec!['.'; chars];
    for slot in out.iter_mut().rev() {
        *slot = alphabet[index % 64];
        index /= 64;
    }
    out.into_iter().collect()
}

impl SpriteDoc {
    /// Sprite vide : un calque transparent, `frames` frames de [`DEFAULT_FRAME_MS`].
    ///
    /// # Errors
    /// [`PixelError::BadSize`], ou `frames` = 0.
    pub fn new(width: u32, height: u32, frames: usize) -> Result<Self, PixelError> {
        check_size(width, height)?;
        if frames == 0 || frames > 1024 {
            return Err(PixelError::BadArgument(format!(
                "{frames} frames demandées : de 1 à 1024"
            )));
        }
        Ok(Self {
            width,
            height,
            layers: vec![Layer {
                name: "calque 1".to_owned(),
                visible: true,
                opacity: 255,
            }],
            frames: (0..frames)
                .map(|_| Frame {
                    duration_ms: DEFAULT_FRAME_MS,
                    cels: vec![Canvas::new(width, height)],
                })
                .collect(),
            clips: Vec::new(),
            palette: None,
        })
    }

    /// Largeur en pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Hauteur en pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    fn frame_error(&self, index: usize) -> PixelError {
        PixelError::FrameNotFound {
            index,
            last: self.frames.len().saturating_sub(1),
            count: self.frames.len(),
        }
    }

    fn layer_error(&self, index: usize) -> PixelError {
        PixelError::LayerNotFound {
            index,
            existing: self
                .layers
                .iter()
                .enumerate()
                .map(|(i, l)| format!("{i} ({})", l.name))
                .collect::<Vec<_>>()
                .join(", "),
        }
    }

    /// Vérifie un indice de frame.
    ///
    /// # Errors
    /// [`PixelError::FrameNotFound`].
    pub fn check_frame(&self, frame: usize) -> Result<(), PixelError> {
        if frame < self.frames.len() {
            Ok(())
        } else {
            Err(self.frame_error(frame))
        }
    }

    /// Image d'un calque dans une frame.
    ///
    /// # Errors
    /// Frame ou calque introuvable.
    pub fn cel(&self, frame: usize, layer: usize) -> Result<&Canvas, PixelError> {
        let f = self
            .frames
            .get(frame)
            .ok_or_else(|| self.frame_error(frame))?;
        f.cels.get(layer).ok_or_else(|| self.layer_error(layer))
    }

    /// Image modifiable d'un calque dans une frame.
    ///
    /// # Errors
    /// Frame ou calque introuvable.
    pub fn cel_mut(&mut self, frame: usize, layer: usize) -> Result<&mut Canvas, PixelError> {
        if frame >= self.frames.len() {
            return Err(self.frame_error(frame));
        }
        if layer >= self.layers.len() {
            return Err(self.layer_error(layer));
        }
        Ok(&mut self.frames[frame].cels[layer])
    }

    /// Ajoute un calque transparent au-dessus. Renvoie son indice.
    pub fn add_layer(&mut self, name: impl Into<String>) -> usize {
        self.layers.push(Layer {
            name: name.into(),
            visible: true,
            opacity: 255,
        });
        let (w, h) = (self.width, self.height);
        for f in &mut self.frames {
            f.cels.push(Canvas::new(w, h));
        }
        self.layers.len() - 1
    }

    /// Supprime un calque (il doit en rester au moins un).
    ///
    /// # Errors
    /// Calque introuvable ou dernier calque.
    pub fn remove_layer(&mut self, layer: usize) -> Result<(), PixelError> {
        if layer >= self.layers.len() {
            return Err(self.layer_error(layer));
        }
        if self.layers.len() == 1 {
            return Err(PixelError::BadArgument(
                "impossible de supprimer le dernier calque".to_owned(),
            ));
        }
        self.layers.remove(layer);
        for f in &mut self.frames {
            f.cels.remove(layer);
        }
        Ok(())
    }

    /// Insère une frame en `at` (défaut : à la fin), copie de `copy_from` ou transparente.
    /// Renvoie son indice. Un clip qui contient `at` ou finit juste avant s'agrandit ; ceux
    /// qui suivent sont décalés.
    ///
    /// # Errors
    /// `at` ou `copy_from` hors limites.
    pub fn add_frame(
        &mut self,
        at: Option<usize>,
        copy_from: Option<usize>,
        duration_ms: Option<u32>,
    ) -> Result<usize, PixelError> {
        let at = at.unwrap_or(self.frames.len());
        if at > self.frames.len() {
            return Err(PixelError::BadArgument(format!(
                "position {at} invalide : de 0 à {} (fin)",
                self.frames.len()
            )));
        }
        let mut frame = match copy_from {
            Some(i) => self
                .frames
                .get(i)
                .cloned()
                .ok_or_else(|| self.frame_error(i))?,
            None => Frame {
                duration_ms: DEFAULT_FRAME_MS,
                cels: self
                    .layers
                    .iter()
                    .map(|_| Canvas::new(self.width, self.height))
                    .collect(),
            },
        };
        if let Some(ms) = duration_ms {
            frame.duration_ms = ms.max(1);
        }
        self.frames.insert(at, frame);
        // Une frame insérée dans un clip ou juste après sa fin l'agrandit (comme dans
        // Aseprite) ; les clips situés après sont décalés.
        for clip in &mut self.clips {
            if clip.from >= at {
                clip.from += 1;
                clip.to += 1;
            } else if clip.to + 1 >= at {
                clip.to += 1;
            }
        }
        Ok(at)
    }

    /// Supprime une frame (il doit en rester au moins une).
    ///
    /// # Errors
    /// Frame introuvable ou dernière frame.
    pub fn remove_frame(&mut self, frame: usize) -> Result<(), PixelError> {
        self.check_frame(frame)?;
        if self.frames.len() == 1 {
            return Err(PixelError::BadArgument(
                "impossible de supprimer la dernière frame".to_owned(),
            ));
        }
        self.frames.remove(frame);
        let last = self.frames.len() - 1;
        for clip in &mut self.clips {
            if clip.from > frame {
                clip.from -= 1;
            }
            if clip.to >= frame && clip.to > 0 {
                clip.to -= 1;
            }
            clip.from = clip.from.min(last);
            clip.to = clip.to.max(clip.from).min(last);
        }
        Ok(())
    }

    /// Image finale d'une frame : calques visibles fusionnés selon leur opacité.
    ///
    /// # Errors
    /// Frame introuvable.
    pub fn flatten(&self, frame: usize) -> Result<Canvas, PixelError> {
        let f = self
            .frames
            .get(frame)
            .ok_or_else(|| self.frame_error(frame))?;
        let mut out = Canvas::new(self.width, self.height);
        for (layer, cel) in self.layers.iter().zip(&f.cels) {
            if layer.visible && layer.opacity > 0 {
                out.blend_from(cel, 0, 0, layer.opacity);
            }
        }
        Ok(out)
    }

    /// Remplace une couleur par une autre, dans tout le sprite ou seulement une frame et/ou
    /// un calque. Renvoie le nombre de pixels modifiés.
    pub fn recolor(
        &mut self,
        from: Rgba,
        to: Rgba,
        frame: Option<usize>,
        layer: Option<usize>,
    ) -> Result<usize, PixelError> {
        if let Some(f) = frame {
            self.check_frame(f)?;
        }
        if let Some(l) = layer
            && l >= self.layers.len()
        {
            return Err(self.layer_error(l));
        }
        let (from, to) = (from.normalized(), to.normalized());
        let mut changed = 0;
        for (fi, f) in self.frames.iter_mut().enumerate() {
            if frame.is_some_and(|x| x != fi) {
                continue;
            }
            for (li, cel) in f.cels.iter_mut().enumerate() {
                if layer.is_some_and(|x| x != li) {
                    continue;
                }
                let (w, h) = (cel.width() as i32, cel.height() as i32);
                for y in 0..h {
                    for x in 0..w {
                        if cel.get(x, y) == Some(from) && cel.set(x, y, to) {
                            changed += 1;
                        }
                    }
                }
            }
        }
        Ok(changed)
    }

    /// Couleurs utilisées (hors transparent), dans l'ordre d'apparition.
    #[must_use]
    pub fn used_colors(&self) -> Vec<Rgba> {
        let mut seen = HashMap::new();
        let mut out = Vec::new();
        for f in &self.frames {
            for cel in &f.cels {
                for p in cel.pixels() {
                    if p.alpha() > 0 && seen.insert(*p, ()).is_none() {
                        out.push(*p);
                    }
                }
            }
        }
        out
    }

    /// Durée totale de l'animation, en millisecondes.
    #[must_use]
    pub fn total_duration_ms(&self) -> u64 {
        self.frames.iter().map(|f| u64::from(f.duration_ms)).sum()
    }

    /// Vérifie et ajoute (ou remplace, à nom égal) un clip.
    ///
    /// # Errors
    /// Bornes hors limites ou inversées.
    pub fn set_clip(&mut self, clip: Clip) -> Result<(), PixelError> {
        self.check_frame(clip.from)?;
        self.check_frame(clip.to)?;
        if clip.from > clip.to {
            return Err(PixelError::BadArgument(format!(
                "clip « {} » : from ({}) doit être ≤ to ({})",
                clip.name, clip.from, clip.to
            )));
        }
        match self.clips.iter_mut().find(|c| c.name == clip.name) {
            Some(c) => *c = clip,
            None => self.clips.push(clip),
        }
        Ok(())
    }

    /// Écrit le JSON `.sesprite` (sortie déterministe).
    #[must_use]
    pub fn to_json(&self) -> String {
        let alphabet: Vec<char> = PIXEL_ALPHABET.chars().collect();
        let mut colors = vec![Rgba::TRANSPARENT];
        colors.extend(self.used_colors());
        let index: HashMap<Rgba, usize> = colors.iter().enumerate().map(|(i, c)| (*c, i)).collect();
        let mut chars = 1;
        while 64usize.pow(u32::try_from(chars).unwrap_or(4)) < colors.len() {
            chars += 1;
        }
        let frames = self
            .frames
            .iter()
            .map(|f| FrameFile {
                duration_ms: f.duration_ms,
                cels: f
                    .cels
                    .iter()
                    .map(|cel| {
                        cel.pixels()
                            .chunks(self.width as usize)
                            .map(|row| {
                                row.iter()
                                    .map(|p| {
                                        encode_index(
                                            index.get(p).copied().unwrap_or(0),
                                            chars,
                                            &alphabet,
                                        )
                                    })
                                    .collect()
                            })
                            .collect()
                    })
                    .collect(),
            })
            .collect();
        let file = SpriteFile {
            version: SPRITE_VERSION,
            width: self.width,
            height: self.height,
            palette: self.palette.clone(),
            chars_per_pixel: chars,
            colors,
            layers: self.layers.clone(),
            frames,
            clips: self.clips.clone(),
        };
        compact_rows_json(&file)
    }

    /// Lit un `.sesprite`.
    ///
    /// # Errors
    /// [`PixelError::BadFile`] avec la raison précise (version, ligne de mauvaise longueur,
    /// caractère inconnu…).
    pub fn from_json(text: &str, file: &str) -> Result<Self, PixelError> {
        let text = text.trim_start_matches('\u{feff}');
        let bad = |reason: String| PixelError::BadFile {
            file: file.to_owned(),
            reason,
        };
        let f: SpriteFile = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        if f.version != SPRITE_VERSION {
            return Err(bad(format!(
                "version {} non prise en charge (attendue : {SPRITE_VERSION})",
                f.version
            )));
        }
        check_size(f.width, f.height).map_err(|e| bad(e.to_string()))?;
        if f.layers.is_empty() || f.frames.is_empty() {
            return Err(bad("il faut au moins un calque et une frame".to_owned()));
        }
        let cpp = f.chars_per_pixel;
        if !(1..=3).contains(&cpp) {
            return Err(bad(format!("chars_per_pixel = {cpp} : 1 à 3 attendu")));
        }
        let digit: HashMap<char, usize> = PIXEL_ALPHABET
            .chars()
            .enumerate()
            .map(|(i, c)| (c, i))
            .collect();
        let mut frames = Vec::with_capacity(f.frames.len());
        for (fi, frame) in f.frames.into_iter().enumerate() {
            if frame.cels.len() != f.layers.len() {
                return Err(bad(format!(
                    "frame {fi} : {} cels pour {} calques",
                    frame.cels.len(),
                    f.layers.len()
                )));
            }
            let mut cels = Vec::with_capacity(frame.cels.len());
            for (li, rows) in frame.cels.into_iter().enumerate() {
                if rows.len() != f.height as usize {
                    return Err(bad(format!(
                        "frame {fi}, calque {li} : {} lignes, {} attendues",
                        rows.len(),
                        f.height
                    )));
                }
                let mut canvas = Canvas::new(f.width, f.height);
                for (y, row) in rows.iter().enumerate() {
                    let chars: Vec<char> = row.chars().collect();
                    if chars.len() != f.width as usize * cpp {
                        return Err(bad(format!(
                            "frame {fi}, calque {li}, ligne {y} : {} caractères, {} attendus ({} pixels × {cpp})",
                            chars.len(),
                            f.width as usize * cpp,
                            f.width
                        )));
                    }
                    for (x, group) in chars.chunks(cpp).enumerate() {
                        let mut idx = 0usize;
                        for c in group {
                            let d = digit.get(c).ok_or_else(|| {
                                bad(format!(
                                    "frame {fi}, calque {li}, ligne {y} : caractère « {c} » inconnu (alphabet : {PIXEL_ALPHABET})"
                                ))
                            })?;
                            idx = idx * 64 + d;
                        }
                        let color = f.colors.get(idx).ok_or_else(|| {
                            bad(format!(
                                "frame {fi}, calque {li}, ligne {y}, colonne {x} : couleur n° {idx} absente de « colors » ({} couleurs)",
                                f.colors.len()
                            ))
                        })?;
                        canvas.set(x as i32, y as i32, *color);
                    }
                }
                cels.push(canvas);
            }
            frames.push(Frame {
                duration_ms: frame.duration_ms.max(1),
                cels,
            });
        }
        let mut doc = Self {
            width: f.width,
            height: f.height,
            layers: f.layers,
            frames,
            clips: Vec::new(),
            palette: f.palette,
        };
        for clip in f.clips {
            doc.set_clip(clip).map_err(|e| bad(e.to_string()))?;
        }
        Ok(doc)
    }
}

/// JSON indenté, mais chaque cel tient sur une ligne par rangée de pixels : le dessin reste
/// visible dans le fichier.
fn compact_rows_json(file: &SpriteFile) -> String {
    let mut value = serde_json::to_value(file).unwrap_or_default();
    // Remplace chaque cel par un repère, puis réinsère les lignes à la main.
    let mut cels_text = Vec::new();
    if let Some(frames) = value.get_mut("frames").and_then(|v| v.as_array_mut()) {
        for frame in frames {
            if let Some(cels) = frame.get_mut("cels").and_then(|v| v.as_array_mut()) {
                for cel in cels.iter_mut() {
                    let rows: Vec<String> = cel
                        .as_array()
                        .map(|r| {
                            r.iter()
                                .map(|s| serde_json::to_string(s).unwrap_or_default())
                                .collect()
                        })
                        .unwrap_or_default();
                    *cel = serde_json::Value::String(format!("@@CEL{}@@", cels_text.len()));
                    cels_text.push(rows);
                }
            }
        }
    }
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
    for (i, rows) in cels_text.iter().enumerate().rev() {
        let marker = format!("\"@@CEL{i}@@\"");
        let Some(pos) = text.find(&marker) else {
            continue;
        };
        let line_start = text[..pos].rfind('\n').map_or(0, |p| p + 1);
        let indent: String = text[line_start..pos]
            .chars()
            .take_while(|c| *c == ' ')
            .collect();
        let inner = format!("{indent}  ");
        let body = format!("[\n{inner}{}\n{indent}]", rows.join(&format!(",\n{inner}")));
        text.replace_range(pos..pos + marker.len(), &body);
    }
    text + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Brush, Symmetry};

    fn sample() -> SpriteDoc {
        let mut doc = SpriteDoc::new(4, 3, 2).unwrap();
        let top = doc.add_layer("dessus");
        Brush::new(
            doc.cel_mut(0, 0).unwrap(),
            Rgba::rgb(255, 0, 0),
            Symmetry::default(),
        )
        .rect(0, 0, 4, 3, true);
        Brush::new(
            doc.cel_mut(0, top).unwrap(),
            Rgba::WHITE,
            Symmetry::default(),
        )
        .plot(1, 1);
        doc.layers[top].opacity = 128;
        doc.set_clip(Clip {
            name: "idle".into(),
            from: 0,
            to: 1,
            looping: true,
        })
        .unwrap();
        doc
    }

    #[test]
    fn json_round_trip_is_identical_and_readable() {
        let doc = sample();
        let text = doc.to_json();
        assert!(text.contains("\"0000\""), "{text}");
        assert!(text.contains("\".1..\""), "{text}");
        let back = SpriteDoc::from_json(&text, "a.sesprite").unwrap();
        assert_eq!(back, doc);
        assert_eq!(back.to_json(), text);
    }

    #[test]
    fn many_colors_use_two_chars() {
        let mut doc = SpriteDoc::new(10, 10, 1).unwrap();
        for i in 0..100u8 {
            doc.cel_mut(0, 0).unwrap().set(
                i32::from(i % 10),
                i32::from(i / 10),
                Rgba::rgb(i, 0, 0),
            );
        }
        let text = doc.to_json();
        assert!(text.contains("\"chars_per_pixel\": 2"));
        assert_eq!(SpriteDoc::from_json(&text, "x").unwrap(), doc);
    }

    #[test]
    fn flatten_respects_opacity_and_visibility() {
        let mut doc = sample();
        let px = doc.flatten(0).unwrap().get(1, 1).unwrap();
        assert!(px.0[1] > 100 && px.0[1] < 140, "{px:?}");
        doc.layers[1].visible = false;
        assert_eq!(
            doc.flatten(0).unwrap().get(1, 1),
            Some(Rgba::rgb(255, 0, 0))
        );
    }

    #[test]
    fn readable_errors() {
        let doc = sample();
        let err = doc.cel(5, 0).unwrap_err().to_string();
        assert!(err.contains("frame 5") && err.contains("0 à 1"), "{err}");
        let err = doc.cel(0, 3).unwrap_err().to_string();
        assert!(err.contains("0 (calque 1), 1 (dessus)"), "{err}");
        let broken = doc.to_json().replace("\".1..\"", "\".1.\"");
        let err = SpriteDoc::from_json(&broken, "b.sesprite")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("b.sesprite") && err.contains("ligne 1"),
            "{err}"
        );
    }

    #[test]
    fn frames_and_recolor() {
        let mut doc = sample();
        let i = doc.add_frame(Some(1), Some(0), Some(50)).unwrap();
        assert_eq!(i, 1);
        assert_eq!(doc.frames.len(), 3);
        assert_eq!(doc.frames[1].duration_ms, 50);
        assert_eq!(doc.clips[0].to, 2);
        let n = doc
            .recolor(Rgba::rgb(255, 0, 0), Rgba::rgb(0, 0, 255), None, Some(0))
            .unwrap();
        assert_eq!(n, 24);
        doc.remove_frame(0).unwrap();
        assert_eq!(doc.frames.len(), 2);
        assert_eq!((doc.clips[0].from, doc.clips[0].to), (0, 1));
        assert!(doc.add_frame(Some(9), None, None).is_err());
    }
}
