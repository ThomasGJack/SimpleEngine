//! Photos : lecture (PNG, JPEG, orientation et focale notées par le téléphone), réduction,
//! couleurs.

use glam::{Vec2, Vec3};
use rayon::prelude::*;

use crate::PhotoError;

/// Plus grand côté d'une photo de travail.
pub const WORK_SIZE: u32 = 1600;
/// Plus petit côté accepté.
const MIN_SIDE: u32 = 200;
/// Plus grande photo lue (pixels).
const MAX_PIXELS: u64 = 220_000_000;

/// Photo en mémoire, sRGB, trois octets par pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Largeur et hauteur.
    pub size: [u32; 2],
    /// Pixels, ligne par ligne.
    pub data: Vec<u8>,
    /// Focale en pixels, si l'appareil l'a notée.
    pub focal: Option<f64>,
}

/// sRGB (0 à 1) → linéaire.
#[must_use]
pub fn to_linear(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Linéaire (0 à 1) → sRGB.
#[must_use]
pub fn to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Ce que l'appareil a noté dans une photo JPEG.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Notes {
    orientation: u16,
    /// Focale équivalente 24 × 36 (mm).
    focal_35: Option<f64>,
}

/// Lit l'en-tête Exif d'un JPEG ; tout ce qui est douteux est ignoré.
fn notes(bytes: &[u8]) -> Notes {
    let mut out = Notes::default();
    let mut at = 2;
    while let Some(&[0xff, kind, a, b]) = bytes
        .get(at..at + 4)
        .and_then(|s| <&[u8; 4]>::try_from(s).ok())
    {
        let len = usize::from(u16::from_be_bytes([a, b]));
        if kind == 0xda || len < 2 {
            break;
        }
        let Some(body) = bytes.get(at + 4..at + 2 + len) else {
            break;
        };
        if kind == 0xe1 && body.starts_with(b"Exif\0\0") {
            read_tiff(&body[6..], &mut out);
        }
        at += 2 + len;
    }
    out
}

fn read_tiff(t: &[u8], out: &mut Notes) {
    let little = t.starts_with(b"II");
    let u16_at = |i: usize| {
        let b = [*t.get(i)?, *t.get(i + 1)?];
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |i: usize| {
        let b = [*t.get(i)?, *t.get(i + 1)?, *t.get(i + 2)?, *t.get(i + 3)?];
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let mut tables = vec![u32_at(4)];
    let mut read = 0;
    while let Some(Some(start)) = tables.pop() {
        read += 1;
        let start = start as usize;
        if read > 4 {
            return;
        }
        for i in 0..usize::from(u16_at(start).unwrap_or(0)) {
            let e = start + 2 + 12 * i;
            match u16_at(e) {
                Some(0x0112) => out.orientation = u16_at(e + 8).unwrap_or(1),
                Some(0x8769) => tables.push(u32_at(e + 8)),
                Some(0xa405) => {
                    out.focal_35 = u16_at(e + 8)
                        .filter(|&f| (8..=400).contains(&f))
                        .map(f64::from);
                }
                None => return,
                _ => {}
            }
        }
    }
}

impl Picture {
    /// Lit un fichier PNG ou JPEG, la redresse et la réduit à [`WORK_SIZE`].
    ///
    /// # Errors
    /// [`PhotoError::Photo`] si l'image est illisible ou trop petite.
    pub fn decode(bytes: &[u8], name: &str) -> Result<Self, PhotoError> {
        let bad = |m: String| PhotoError::Photo(format!("photo « {name} » : {m}"));
        let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| bad(e.to_string()))?;
        if reader.format().is_none() {
            return Err(bad("format non reconnu ; formats lus : JPEG et PNG (un iPhone peut enregistrer en JPEG : Réglages, Appareil photo, Formats, « Le plus compatible »)".to_owned()));
        }
        let (w, h) = reader.into_dimensions().map_err(|e| bad(e.to_string()))?;
        if u64::from(w) * u64::from(h) > MAX_PIXELS {
            return Err(bad(format!("{w} × {h} pixels, c'est trop grand")));
        }
        if w.min(h) < MIN_SIDE {
            return Err(bad(format!(
                "{w} × {h} pixels, c'est trop petit ; il en faut au moins {MIN_SIDE} de côté"
            )));
        }
        let img = image::load_from_memory(bytes).map_err(|e| bad(e.to_string()))?;
        // Un détourage déjà fait (PNG transparent) est posé sur du gris.
        let rgba = img.to_rgba8();
        let mut data: Vec<u8> = Vec::with_capacity(3 * (w * h) as usize);
        for p in rgba.pixels() {
            let a = u32::from(p[3]);
            data.extend(
                [p[0], p[1], p[2]].map(|c| ((u32::from(c) * a + 128 * (255 - a)) / 255) as u8),
            );
        }
        let info = if bytes.starts_with(&[0xff, 0xd8]) {
            notes(bytes)
        } else {
            Notes::default()
        };
        let focal = info
            .focal_35
            .map(|f| f / 43.2666 * (f64::from(w).powi(2) + f64::from(h).powi(2)).sqrt());
        let out = Self {
            size: [w, h],
            data,
            focal,
        };
        Ok(out.turned(info.orientation).shrunk(WORK_SIZE))
    }

    /// Applique l'orientation notée par l'appareil (1 à 8).
    fn turned(self, orientation: u16) -> Self {
        let [w, h] = self.size;
        let size = if orientation >= 5 { [h, w] } else { [w, h] };
        if !(2..=8).contains(&orientation) {
            return self;
        }
        let mut data = Vec::with_capacity(self.data.len());
        for y in 0..size[1] {
            for x in 0..size[0] {
                let (sx, sy) = match orientation {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    _ => (w - 1 - y, x),
                };
                let at = 3 * (sy * w + sx) as usize;
                data.extend_from_slice(&self.data[at..at + 3]);
            }
        }
        Self {
            size,
            data,
            focal: self.focal,
        }
    }

    /// Réduit pour que le grand côté ne dépasse pas `side` (moyenne des pixels couverts).
    #[must_use]
    pub fn shrunk(self, side: u32) -> Self {
        let [w, h] = self.size;
        let big = w.max(h);
        if big <= side {
            return self;
        }
        let k = f64::from(side) / f64::from(big);
        let size = [w, h].map(|v| ((f64::from(v) * k).round() as u32).max(1));
        Self {
            data: self.crop([0.0, 0.0], [w as f32, h as f32], size),
            size,
            focal: self.focal.map(|f| f * k),
        }
    }

    /// Rééchantillonne le rectangle `[at, at + span]` en `size` pixels, sans crénelage ; ce qui
    /// sort de l'image répète le bord.
    #[must_use]
    pub fn crop(&self, at: [f32; 2], span: [f32; 2], size: [u32; 2]) -> Vec<u8> {
        let step = [span[0] / size[0] as f32, span[1] / size[1] as f32];
        // Autant d'échantillons que de pixels couverts.
        let n = step.map(|s| (s.ceil() as u32).clamp(1, 32));
        (0..size[1])
            .into_par_iter()
            .flat_map_iter(|y| {
                (0..size[0]).flat_map(move |x| {
                    let mut sum = Vec3::ZERO;
                    for j in 0..n[1] {
                        for i in 0..n[0] {
                            let u = at[0] + (x as f32 + (i as f32 + 0.5) / n[0] as f32) * step[0];
                            let v = at[1] + (y as f32 + (j as f32 + 0.5) / n[1] as f32) * step[1];
                            sum += self.sample(u, v);
                        }
                    }
                    let c = sum / (n[0] * n[1]) as f32;
                    [c.x, c.y, c.z].map(|v| v.round() as u8)
                })
            })
            .collect()
    }

    fn at(&self, x: i64, y: i64) -> Vec3 {
        let [w, h] = self.size.map(i64::from);
        let i = 3 * (y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize;
        Vec3::new(
            f32::from(self.data[i]),
            f32::from(self.data[i + 1]),
            f32::from(self.data[i + 2]),
        )
    }

    /// Couleur sRGB (0 à 255) au point `(x, y)`, centre du premier pixel en (0,5 ; 0,5).
    #[must_use]
    pub fn sample(&self, x: f32, y: f32) -> Vec3 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (tx, ty) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let top = self.at(x0, y0).lerp(self.at(x0 + 1, y0), tx);
        let low = self.at(x0, y0 + 1).lerp(self.at(x0 + 1, y0 + 1), tx);
        top.lerp(low, ty)
    }

    /// Couleur linéaire d'une texture répétée, `v` vers le haut (convention des fichiers OBJ).
    pub(crate) fn wrap(&self, uv: Vec2) -> Vec3 {
        let [w, h] = self.size.map(|v| v as f32);
        let q = uv - uv.floor();
        let c = self.sample(q.x * w, (1.0 - q.y) * h) / 255.0;
        Vec3::new(to_linear(c.x), to_linear(c.y), to_linear(c.z))
    }

    /// Niveaux de gris, 0 à 1.
    #[must_use]
    pub fn gray(&self) -> Vec<f32> {
        self.data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                (0.299 * f32::from(c[0]) + 0.587 * f32::from(c[1]) + 0.114 * f32::from(c[2]))
                    / 255.0
            })
            .collect()
    }

    /// Octets entrelacés → plans `[3, h, w]` entre 0 et 1, comme les réseaux les lisent.
    #[must_use]
    pub fn planes(data: &[u8]) -> Vec<f32> {
        (0..3)
            .flat_map(|c| {
                data.iter()
                    .skip(c)
                    .step_by(3)
                    .map(|&v| f32::from(v) / 255.0)
            })
            .collect()
    }

    /// Fichier PNG.
    ///
    /// # Errors
    /// [`PhotoError::Photo`] si l'image est vide.
    pub fn png(&self) -> Result<Vec<u8>, PhotoError> {
        use image::ImageEncoder;
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(
                &self.data,
                self.size[0],
                self.size[1],
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| PhotoError::Photo(e.to_string()))?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn striped(w: u32, h: u32) -> Picture {
        Picture {
            size: [w, h],
            data: (0..w * h)
                .flat_map(|i| [(i % w) as u8, (i / w) as u8, 7])
                .collect(),
            focal: Some(500.0),
        }
    }

    #[test]
    fn a_phone_photo_is_put_upright() {
        // Orientation 6 : le haut de la scène est à droite du capteur.
        let p = striped(5, 3).turned(6);
        assert_eq!(p.size, [3, 5]);
        assert_eq!(&p.data[..3], &[0, 2, 7]);
        let back = striped(5, 3).turned(6).turned(8);
        assert_eq!(back, striped(5, 3));
        assert_eq!(striped(5, 3).turned(3).turned(3), striped(5, 3));
    }

    #[test]
    fn exif_gives_orientation_and_focal() {
        let mut t = b"II*\0\x08\0\0\0\x02\0".to_vec();
        t.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        t.extend([0x69, 0x87, 4, 0, 1, 0, 0, 0, 38, 0, 0, 0]);
        t.extend([0, 0, 0, 0]);
        t.extend([1, 0, 0x05, 0xa4, 3, 0, 1, 0, 0, 0, 26, 0, 0, 0]);
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpeg.extend(((t.len() + 8) as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(&t);
        assert_eq!(
            notes(&jpeg),
            Notes {
                orientation: 6,
                focal_35: Some(26.0)
            }
        );
        // Coupé n'importe où : jamais d'erreur.
        for n in 0..jpeg.len() {
            notes(&jpeg[..n]);
        }
    }

    #[test]
    fn unreadable_photos_say_why() {
        let e = Picture::decode(b"pas une image", "a.heic")
            .unwrap_err()
            .to_string();
        assert!(e.contains("JPEG"), "{e}");
        let small = striped(20, 20).png().unwrap();
        let e = Picture::decode(&small, "b.png").unwrap_err().to_string();
        assert!(e.contains("trop petit"), "{e}");
    }
}
