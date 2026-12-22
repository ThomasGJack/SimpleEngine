//! Lecture et écriture en flux, sous la forme attendue par `zip`.
//!
//! Le paramètre de durée de vie `'a` vient du paquet d'origine (dictionnaire emprunté). Il ne
//! sert pas ici, mais les types de `zip` l'écrivent.

/// Décompression à la lecture.
pub mod read {
    use std::io::{self, BufRead, Read};
    use std::marker::PhantomData;

    use structured_zstd::decoding::StreamingDecoder;

    /// Lecteur qui décompresse les trames zstd de `R`.
    pub struct Decoder<'a, R: BufRead> {
        inner: StreamingDecoder<R, structured_zstd::decoding::FrameDecoder>,
        lifetime: PhantomData<&'a ()>,
    }

    impl<R: BufRead> Decoder<'static, R> {
        /// Décompresse `reader`. Rien n'est lu avant la première lecture.
        ///
        /// # Errors
        /// Jamais avec le codec actuel ; `reader` serait alors rendu à l'appelant.
        pub fn try_with_buffer(reader: R) -> Result<Self, (R, io::Error)> {
            Ok(Self {
                inner: StreamingDecoder::new(reader),
                lifetime: PhantomData,
            })
        }
    }

    impl<R: BufRead> Decoder<'_, R> {
        /// Lecteur d'origine.
        #[must_use]
        pub fn get_ref(&self) -> &R {
            self.inner.get_ref()
        }

        /// Rend le lecteur d'origine.
        #[must_use]
        pub fn finish(self) -> R {
            self.inner.into_inner()
        }
    }

    impl<R: BufRead> Read for Decoder<'_, R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.inner.read(buf)
        }
    }
}

/// Compression à l'écriture.
pub mod write {
    use std::io::{self, Write};
    use std::marker::PhantomData;

    use structured_zstd::encoding::StreamingEncoder;

    /// Écrivain qui compresse vers `W` ; [`Encoder::finish`] termine la trame.
    pub struct Encoder<'a, W: Write> {
        inner: StreamingEncoder<W>,
        lifetime: PhantomData<&'a ()>,
    }

    impl<W: Write> Encoder<'static, W> {
        /// Compresse vers `writer` au niveau `level`.
        ///
        /// # Errors
        /// Réglage refusé par le codec.
        pub fn new(writer: W, level: i32) -> io::Result<Self> {
            let mut inner = StreamingEncoder::new(writer, crate::level(level));
            // Comme la bibliothèque C ; une archive zip porte déjà un CRC par fichier.
            inner.set_content_checksum(false)?;
            Ok(Self {
                inner,
                lifetime: PhantomData,
            })
        }
    }

    impl<W: Write> Encoder<'_, W> {
        /// Écrivain d'origine.
        #[must_use]
        pub fn get_ref(&self) -> &W {
            self.inner.get_ref()
        }

        /// Écrivain d'origine ; y écrire directement abîmerait la trame en cours.
        pub fn get_mut(&mut self) -> &mut W {
            self.inner.get_mut()
        }

        /// Termine la trame et rend l'écrivain d'origine.
        ///
        /// # Errors
        /// Écriture impossible.
        pub fn finish(self) -> io::Result<W> {
            self.inner.finish()
        }
    }

    impl<W: Write> Write for Encoder<'_, W> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.inner.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }
}
