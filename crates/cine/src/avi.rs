//! Vidéo AVI MJPEG écrite à la main (conteneur RIFF + images JPEG) : lisible par VLC,
//! le lecteur Windows, ffmpeg, les navigateurs de fichiers… sans dépendance externe.

use crate::CineError;

/// Assemble une vidéo AVI MJPEG en mémoire, image par image.
#[derive(Debug, Clone)]
pub struct AviWriter {
    width: u32,
    height: u32,
    fps: u32,
    frames: Vec<Vec<u8>>,
    /// Échantillons mono 16 bits et leur fréquence (Hz).
    sound: Option<(Vec<i16>, u32)>,
}

/// Informations lues dans un fichier AVI (validation, tests, outil MCP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AviInfo {
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Images par seconde.
    pub fps: u32,
    /// Nombre d'images annoncé dans l'en-tête.
    pub declared_frames: u32,
    /// Nombre d'images réellement présentes (`00dc`).
    pub frames: u32,
    /// Entrées de l'index `idx1`.
    pub index_entries: u32,
    /// Codec de la piste vidéo (ex. `MJPG`).
    pub codec: String,
    /// Fréquence de la piste de son (Hz) ; 0 : vidéo muette.
    pub sound_rate: u32,
}

impl AviWriter {
    /// Vidéo `width` × `height` à `fps` images par seconde.
    #[must_use]
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        Self {
            width,
            height,
            fps: fps.max(1),
            frames: Vec::new(),
            sound: None,
        }
    }

    /// Ajoute une piste de son mono (échantillons de -1 à 1), qui commence avec la première image.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn with_sound(self, samples: &[f32], rate: u32) -> Self {
        let pcm = (samples.iter())
            .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
            .collect();
        Self {
            sound: Some((pcm, rate.max(1))),
            ..self
        }
    }

    /// Descriptif de la piste de son.
    #[allow(clippy::cast_possible_truncation)]
    fn sound_header(pcm: &[i16], rate: u32) -> Vec<u8> {
        let mut strh = Vec::with_capacity(56);
        strh.extend_from_slice(b"auds");
        for v in [
            0u32,
            0,
            0,
            0,
            1,
            rate,
            0,
            pcm.len() as u32,
            rate * 2,
            u32::MAX,
            2,
        ] {
            // dwHandler, dwFlags, wPriority+wLanguage, dwInitialFrames, dwScale, dwRate, dwStart,
            // dwLength, dwSuggestedBufferSize, dwQuality, dwSampleSize
            strh.extend_from_slice(&v.to_le_bytes());
        }
        strh.extend_from_slice(&[0; 8]);
        // WAVEFORMATEX sans extension : PCM, une voie, 16 bits.
        let mut strf = Vec::with_capacity(16);
        strf.extend_from_slice(&1u16.to_le_bytes());
        strf.extend_from_slice(&1u16.to_le_bytes());
        strf.extend_from_slice(&rate.to_le_bytes());
        strf.extend_from_slice(&(rate * 2).to_le_bytes());
        strf.extend_from_slice(&2u16.to_le_bytes());
        strf.extend_from_slice(&16u16.to_le_bytes());
        let mut strl = b"strl".to_vec();
        chunk(&mut strl, b"strh", &strh);
        chunk(&mut strl, b"strf", &strf);
        strl
    }

    /// Ajoute une image déjà encodée en JPEG.
    pub fn push_jpeg(&mut self, jpeg: Vec<u8>) {
        self.frames.push(jpeg);
    }

    /// Nombre d'images ajoutées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// `true` si aucune image.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Octets du fichier `.avi` complet.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn finish(&self) -> Vec<u8> {
        let n = self.frames.len() as u32;
        let max_frame = self.frames.iter().map(Vec::len).max().unwrap_or(0) as u32;
        let micro = 1_000_000 / self.fps;

        let mut avih = Vec::with_capacity(56);
        for v in [
            micro,
            max_frame.saturating_mul(self.fps),
            0,
            0x10, // AVIF_HASINDEX
            n,
            0,
            1 + u32::from(self.sound.is_some()),
            max_frame,
            self.width,
            self.height,
            0,
            0,
            0,
            0,
        ] {
            avih.extend_from_slice(&v.to_le_bytes());
        }

        let mut strh = Vec::with_capacity(56);
        strh.extend_from_slice(b"vids");
        strh.extend_from_slice(b"MJPG");
        for v in [0u32, 0, 0, 1, self.fps, 0, n, max_frame, u32::MAX, 0] {
            // dwFlags, wPriority+wLanguage, dwInitialFrames, dwScale, dwRate, dwStart,
            // dwLength, dwSuggestedBufferSize, dwQuality, dwSampleSize
            strh.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0u16, 0, self.width as u16, self.height as u16] {
            strh.extend_from_slice(&v.to_le_bytes());
        }

        let mut strf = Vec::with_capacity(40);
        strf.extend_from_slice(&40u32.to_le_bytes());
        strf.extend_from_slice(&self.width.to_le_bytes());
        strf.extend_from_slice(&self.height.to_le_bytes());
        strf.extend_from_slice(&1u16.to_le_bytes());
        strf.extend_from_slice(&24u16.to_le_bytes());
        strf.extend_from_slice(b"MJPG");
        for v in [self.width * self.height * 3, 0, 0, 0, 0] {
            strf.extend_from_slice(&v.to_le_bytes());
        }

        let mut strl = Vec::new();
        strl.extend_from_slice(b"strl");
        chunk(&mut strl, b"strh", &strh);
        chunk(&mut strl, b"strf", &strf);

        let mut hdrl = Vec::new();
        hdrl.extend_from_slice(b"hdrl");
        chunk(&mut hdrl, b"avih", &avih);
        chunk(&mut hdrl, b"LIST", &strl);
        if let Some((pcm, rate)) = &self.sound {
            chunk(&mut hdrl, b"LIST", &Self::sound_header(pcm, *rate));
        }

        let mut movi = Vec::new();
        movi.extend_from_slice(b"movi");
        let mut idx1 = Vec::with_capacity(self.frames.len() * 16);
        for (i, frame) in self.frames.iter().enumerate() {
            // Le son de l'image juste avant elle, pour que le lecteur l'ait à temps.
            if let Some((pcm, rate)) = &self.sound {
                let at = |i: usize| {
                    ((i as u64 * u64::from(*rate) / u64::from(self.fps)) as usize).min(pcm.len())
                };
                let last = i + 1 == self.frames.len();
                let part = &pcm[at(i)..if last { pcm.len() } else { at(i + 1) }];
                if !part.is_empty() {
                    let bytes: Vec<u8> = part.iter().flat_map(|s| s.to_le_bytes()).collect();
                    let offset = movi.len() as u32;
                    chunk(&mut movi, b"01wb", &bytes);
                    idx1.extend_from_slice(b"01wb");
                    idx1.extend_from_slice(&0x10u32.to_le_bytes());
                    idx1.extend_from_slice(&offset.to_le_bytes());
                    idx1.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                }
            }
            // Décalage depuis le « movi » de la liste.
            let offset = movi.len() as u32;
            chunk(&mut movi, b"00dc", frame);
            idx1.extend_from_slice(b"00dc");
            idx1.extend_from_slice(&0x10u32.to_le_bytes()); // AVIIF_KEYFRAME
            idx1.extend_from_slice(&offset.to_le_bytes());
            idx1.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        }

        let mut body = Vec::new();
        body.extend_from_slice(b"AVI ");
        chunk(&mut body, b"LIST", &hdrl);
        chunk(&mut body, b"LIST", &movi);
        chunk(&mut body, b"idx1", &idx1);

        let mut out = Vec::with_capacity(body.len() + 8);
        chunk(&mut out, b"RIFF", &body);
        out
    }
}

#[allow(clippy::cast_possible_truncation)]
fn chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

/// Encode une image RGBA en JPEG (`quality` 1 à 100).
///
/// # Errors
/// Taille incohérente ou erreur de l'encodeur.
pub fn encode_jpeg(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<Vec<u8>, CineError> {
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        return Err(CineError::Image(format!(
            "{} octets reçus pour une image {width}×{height} ({expected} attendus)",
            rgba.len()
        )));
    }
    let rgb: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| CineError::Image(e.to_string()))?;
    Ok(out)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Lit l'en-tête et compte les images d'un fichier AVI.
///
/// # Errors
/// Fichier qui n'est pas un AVI valide (message lisible).
pub fn inspect_avi(bytes: &[u8]) -> Result<AviInfo, CineError> {
    let bad = |what: &str| CineError::Invalid(format!("fichier AVI invalide : {what}"));
    if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"AVI ") {
        return Err(bad("en-tête RIFF/AVI absent"));
    }
    let mut info = AviInfo {
        width: 0,
        height: 0,
        fps: 0,
        declared_frames: 0,
        frames: 0,
        index_entries: 0,
        codec: String::new(),
        sound_rate: 0,
    };
    walk(bytes, 12, bytes.len(), &mut info).ok_or_else(|| bad("bloc tronqué"))?;
    if info.width == 0 {
        return Err(bad("bloc « avih » absent"));
    }
    Ok(info)
}

fn walk(b: &[u8], mut at: usize, end: usize, info: &mut AviInfo) -> Option<()> {
    while at + 8 <= end {
        let id = b.get(at..at + 4)?;
        let size = u32_at(b, at + 4)? as usize;
        let data = at + 8;
        if data + size > b.len() {
            return None;
        }
        match id {
            b"LIST" => walk(b, data + 4, data + size, info)?,
            b"avih" => {
                info.declared_frames = u32_at(b, data + 16)?;
                info.width = u32_at(b, data + 32)?;
                info.height = u32_at(b, data + 36)?;
            }
            b"strh" if b.get(data..data + 4)? == b"auds" => {
                info.sound_rate = u32_at(b, data + 24)?;
            }
            b"strh" => {
                info.codec = String::from_utf8_lossy(b.get(data + 4..data + 8)?).into_owned();
                let scale = u32_at(b, data + 20)?.max(1);
                info.fps = u32_at(b, data + 24)? / scale;
            }
            b"00dc" => info.frames += 1,
            b"idx1" => info.index_entries = u32::try_from(size / 16).ok()?,
            _ => {}
        }
        at = data + size + size % 2;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_track_goes_with_the_images() {
        let mut avi = AviWriter::new(8, 4, 10).with_sound(&[0.5; 2400], 8000);
        for _ in 0..3 {
            avi.push_jpeg(encode_jpeg(&[90, 64, 200, 255].repeat(32), 8, 4, 80).unwrap());
        }
        let bytes = avi.finish();
        let info = inspect_avi(&bytes).unwrap();
        assert_eq!((info.frames, info.fps, info.sound_rate), (3, 10, 8000));
        assert_eq!(info.index_entries, 6);
        let sound = bytes.windows(4).filter(|w| w == b"01wb").count();
        assert_eq!(sound, 6, "trois morceaux et leurs trois entrées d'index");
    }

    #[test]
    fn writes_a_readable_mjpeg_avi() {
        let mut avi = AviWriter::new(8, 4, 12);
        for shade in [0u8, 128, 255] {
            let rgba = [shade, 64, 200, 255].repeat(32);
            avi.push_jpeg(encode_jpeg(&rgba, 8, 4, 80).unwrap());
        }
        let bytes = avi.finish();
        let info = inspect_avi(&bytes).unwrap();
        assert_eq!(
            info,
            AviInfo {
                width: 8,
                height: 4,
                fps: 12,
                declared_frames: 3,
                frames: 3,
                index_entries: 3,
                codec: "MJPG".into(),
                sound_rate: 0,
            }
        );
        assert!(inspect_avi(b"RIFF....WAVE").is_err());
        assert!(encode_jpeg(&[0; 3], 8, 4, 80).is_err());
    }
}
