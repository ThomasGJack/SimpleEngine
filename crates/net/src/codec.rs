//! Écriture / lecture binaire compacte (petit-boutiste) des messages fréquents.

use crate::NetError;

/// Tampon d'écriture binaire.
#[derive(Debug, Default, Clone)]
pub struct ByteWriter {
    buf: Vec<u8>,
}

impl ByteWriter {
    /// Tampon vide avec une capacité initiale.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
        }
    }

    /// Octet.
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    /// Octet signé.
    pub fn i8(&mut self, v: i8) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Entier 16 bits.
    pub fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Entier signé 16 bits.
    pub fn i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Entier 32 bits.
    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Flottant 32 bits.
    pub fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Octets écrits.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        self.buf
    }

    /// Nombre d'octets écrits.
    #[must_use]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// `true` si rien n'a été écrit.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

/// Lecteur binaire ; chaque lecture vérifie qu'il reste assez d'octets.
#[derive(Debug)]
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> ByteReader<'a> {
    /// Lit `data`, qui doit contenir un message `what` (pour les erreurs).
    #[must_use]
    pub fn new(data: &'a [u8], what: &'static str) -> Self {
        Self { data, pos: 0, what }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], NetError> {
        let end = self.pos + N;
        let bytes = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| NetError::Decode {
                what: self.what,
                reason: format!(
                    "message tronqué : {} octets, lecture de {N} octets à la position {}",
                    self.data.len(),
                    self.pos
                ),
            })?;
        self.pos = end;
        let mut out = [0; N];
        out.copy_from_slice(bytes);
        Ok(out)
    }

    /// Octet.
    ///
    /// # Errors
    /// Message tronqué.
    pub fn u8(&mut self) -> Result<u8, NetError> {
        Ok(self.take::<1>()?[0])
    }

    /// Octet signé.
    ///
    /// # Errors
    /// Message tronqué.
    pub fn i8(&mut self) -> Result<i8, NetError> {
        Ok(i8::from_le_bytes(self.take::<1>()?))
    }

    /// Entier 16 bits.
    ///
    /// # Errors
    /// Message tronqué.
    pub fn u16(&mut self) -> Result<u16, NetError> {
        Ok(u16::from_le_bytes(self.take()?))
    }

    /// Entier signé 16 bits.
    ///
    /// # Errors
    /// Message tronqué.
    pub fn i16(&mut self) -> Result<i16, NetError> {
        Ok(i16::from_le_bytes(self.take()?))
    }

    /// Entier 32 bits.
    ///
    /// # Errors
    /// Message tronqué.
    pub fn u32(&mut self) -> Result<u32, NetError> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    /// Flottant 32 bits.
    ///
    /// # Errors
    /// Message tronqué.
    pub fn f32(&mut self) -> Result<f32, NetError> {
        Ok(f32::from_le_bytes(self.take()?))
    }

    /// Octets restants.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_truncation() {
        let mut w = ByteWriter::default();
        w.u8(7);
        w.i8(-3);
        w.u16(513);
        w.u32(70_000);
        w.f32(1.5);
        let bytes = w.finish();
        let mut r = ByteReader::new(&bytes, "test");
        assert_eq!(r.u8().unwrap(), 7);
        assert_eq!(r.i8().unwrap(), -3);
        assert_eq!(r.u16().unwrap(), 513);
        assert_eq!(r.u32().unwrap(), 70_000);
        assert_eq!(r.f32().unwrap(), 1.5);
        assert_eq!(r.remaining(), 0);
        let err = r.u32().unwrap_err().to_string();
        assert!(err.contains("tronqué") && err.contains("test"), "{err}");
    }
}
