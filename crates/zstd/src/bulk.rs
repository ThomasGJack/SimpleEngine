//! Compression et décompression de trames entières en mémoire.

use std::io;

use structured_zstd::decoding::{DictionaryHandle, FrameDecoder, decompressed_bound};
use structured_zstd::encoding::FrameCompressor;

use crate::invalid;

/// Marge après les données décompressées : le décodeur y copie par blocs de 32 octets.
const DECODE_MARGIN: usize = structured_zstd::WILDCOPY_OVERLENGTH;

/// Compresse `data` en une trame (la taille d'origine est écrite dans l'en-tête).
///
/// # Errors
/// Jamais avec le codec actuel ; le type reste celui du paquet d'origine.
pub fn compress(data: &[u8], level: i32) -> io::Result<Vec<u8>> {
    Compressor::new(level)?.compress(data)
}

/// Décompresse `frame`, au plus `capacity` octets.
///
/// # Errors
/// Trame invalide, ou plus de `capacity` octets une fois décompressée.
pub fn decompress(frame: &[u8], capacity: usize) -> io::Result<Vec<u8>> {
    Decompressor::new()?.decompress(frame, capacity)
}

/// Compresseur réutilisable : ses tables et son dictionnaire servent d'une trame à l'autre.
///
/// Les trames ne portent ni somme de contrôle ni numéro de dictionnaire : le transport vérifie
/// déjà les données, et les deux côtés connaissent le dictionnaire.
pub struct Compressor {
    inner: FrameCompressor,
}

impl Compressor {
    /// Compresseur sans dictionnaire.
    ///
    /// # Errors
    /// Jamais avec le codec actuel.
    pub fn new(level: i32) -> io::Result<Self> {
        Self::with_dictionary(level, &[])
    }

    /// Compresseur avec un dictionnaire entraîné, ou un simple contenu brut (vide : aucun).
    ///
    /// # Errors
    /// Dictionnaire entraîné abîmé.
    pub fn with_dictionary(level: i32, dictionary: &[u8]) -> io::Result<Self> {
        let mut inner = FrameCompressor::new(crate::level(level));
        if !dictionary.is_empty() {
            let dictionary =
                structured_zstd::decoding::Dictionary::from_serialized_or_raw_content(dictionary)
                    .map_err(invalid)?;
            inner.set_dictionary(dictionary).map_err(invalid)?;
        }
        inner.set_content_checksum(false);
        inner.set_dictionary_id_flag(false);
        Ok(Self { inner })
    }

    /// Compresse `data` en une trame.
    ///
    /// # Errors
    /// Jamais avec le codec actuel.
    pub fn compress(&mut self, data: &[u8]) -> io::Result<Vec<u8>> {
        Ok(self.inner.compress_independent_frame(data))
    }
}

/// Décompresseur réutilisable.
pub struct Decompressor {
    inner: FrameDecoder,
    dictionary: Option<DictionaryHandle>,
}

impl Decompressor {
    /// Décompresseur sans dictionnaire.
    ///
    /// # Errors
    /// Jamais avec le codec actuel.
    pub fn new() -> io::Result<Self> {
        Self::with_dictionary(&[])
    }

    /// Décompresseur qui applique `dictionary` à chaque trame (vide : aucun).
    ///
    /// # Errors
    /// Dictionnaire entraîné abîmé.
    pub fn with_dictionary(dictionary: &[u8]) -> io::Result<Self> {
        let dictionary = if dictionary.is_empty() {
            None
        } else {
            Some(DictionaryHandle::from_serialized_or_raw_content(dictionary).map_err(invalid)?)
        };
        Ok(Self {
            inner: FrameDecoder::new(),
            dictionary,
        })
    }

    /// Décompresse `frame`, au plus `capacity` octets : la mémoire réservée ne dépasse jamais
    /// `capacity`, quoi que l'en-tête annonce.
    ///
    /// # Errors
    /// Trame invalide, ou plus de `capacity` octets une fois décompressée.
    pub fn decompress(&mut self, frame: &[u8], capacity: usize) -> io::Result<Vec<u8>> {
        let bound =
            decompressed_bound(frame).map_err(|e| invalid(format!("trame invalide : {e:?}")))?;
        let size = usize::try_from(bound).map_or(capacity, |b| b.min(capacity));
        let mut out = vec![0_u8; size.saturating_add(DECODE_MARGIN)];
        let written = match &self.dictionary {
            Some(d) => self.inner.decode_all_with_dict_handle(frame, &mut out, d),
            None => self.inner.decode_all(frame, &mut out),
        }
        .map_err(invalid)?;
        if written > capacity {
            return Err(invalid(format!(
                "trame trop grande : {written} octets, {capacity} acceptés"
            )));
        }
        out.truncate(written);
        Ok(out)
    }
}
