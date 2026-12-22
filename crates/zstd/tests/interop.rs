//! Compatibilité avec la bibliothèque C (zstd 1.6.0) et tenue face à des trames abîmées.
//!
//! Les fichiers de `tests/data` ont été écrits par la bibliothèque C à partir de [`sample`] :
//! les archives et paquets déjà distribués doivent rester lisibles.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufReader, Read, Write};

use zstd::bulk::{Compressor, Decompressor, compress, decompress};

const DICTIONARY: &[u8] = include_bytes!("../../net/data/reliable.zdict");
const C_LEVEL_1: &[u8] = include_bytes!("data/c_niveau_1.zst");
const C_LEVEL_19: &[u8] = include_bytes!("data/c_niveau_19.zst");
const C_STREAM: &[u8] = include_bytes!("data/c_flux.zst");
const C_DICTIONARY: &[u8] = include_bytes!("data/c_dictionnaire.zst");

/// Générateur déterministe (SplitMix64).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Texte de référence des fichiers de `tests/data` (ne pas changer).
fn sample(lines: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..lines {
        let x = i.wrapping_mul(2_654_435_761) >> 20;
        out.extend_from_slice(
            format!("{{\"spawn\":{{\"net_id\":{i},\"components\":{{\"Name\":\"bot_{x:04}\",\"x\":{x}}}}}}}\n")
                .as_bytes(),
        );
    }
    out
}

fn stream_decode(frame: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    zstd::Decoder::try_with_buffer(BufReader::new(frame))
        .map_err(|(_, e)| e)?
        .read_to_end(&mut out)?;
    Ok(out)
}

#[test]
fn reads_frames_written_by_the_c_library() {
    let big = sample(6000);
    assert_eq!(decompress(C_LEVEL_1, big.len()).unwrap(), big);
    assert_eq!(decompress(C_LEVEL_19, big.len()).unwrap(), big);
    // Trame en flux : l'en-tête n'annonce pas la taille.
    assert_eq!(decompress(C_STREAM, big.len()).unwrap(), big);
    for frame in [C_LEVEL_1, C_LEVEL_19, C_STREAM] {
        assert_eq!(stream_decode(frame).unwrap(), big);
    }
    let small = sample(3);
    let mut with_dictionary = Decompressor::with_dictionary(DICTIONARY).unwrap();
    assert_eq!(
        with_dictionary.decompress(C_DICTIONARY, 1 << 20).unwrap(),
        small
    );
}

#[test]
fn round_trips_every_shape_of_data() {
    let mut rng = Rng(148);
    let noise: Vec<u8> = (0..200_000).map(|_| rng.next() as u8).collect();
    let cases = [
        Vec::new(),
        vec![7],
        vec![0; 300_000],
        sample(1),
        sample(4000),
        noise,
    ];
    for level in [-5, 1, 3, 19] {
        let mut plain = Compressor::new(level).unwrap();
        let mut trained = Compressor::with_dictionary(level, DICTIONARY).unwrap();
        let mut raw = Compressor::with_dictionary(level, &sample(5)).unwrap();
        let mut plain_back = Decompressor::new().unwrap();
        let mut trained_back = Decompressor::with_dictionary(DICTIONARY).unwrap();
        let mut raw_back = Decompressor::with_dictionary(&sample(5)).unwrap();
        for data in &cases {
            for (codec, back) in [
                (&mut plain, &mut plain_back),
                (&mut trained, &mut trained_back),
                (&mut raw, &mut raw_back),
            ] {
                let frame = codec.compress(data).unwrap();
                assert_eq!(&back.decompress(&frame, data.len()).unwrap(), data);
            }
        }
    }
}

#[test]
fn writes_and_reads_a_stream_in_small_pieces() {
    let data = sample(3000);
    let mut encoder = zstd::Encoder::new(Vec::new(), 19).unwrap();
    for piece in data.chunks(777) {
        encoder.write_all(piece).unwrap();
    }
    let frame = encoder.finish().unwrap();
    assert!(frame.len() * 5 < data.len());
    let mut decoder = zstd::Decoder::try_with_buffer(BufReader::new(&frame[..]))
        .map_err(|(_, e)| e)
        .unwrap();
    let (mut out, mut piece) = (Vec::new(), [0_u8; 333]);
    loop {
        let n = decoder.read(&mut piece).unwrap();
        if n == 0 {
            break;
        }
        out.extend_from_slice(&piece[..n]);
    }
    assert_eq!(out, data);
}

#[test]
fn refuses_more_than_the_capacity() {
    let bomb = compress(&vec![0; 4_000_000], 1).unwrap();
    assert!(bomb.len() < 1000);
    assert!(decompress(&bomb, 3_999_999).is_err());
    assert!(decompress(&bomb, 10).is_err());
    assert_eq!(decompress(&bomb, 4_000_000).unwrap().len(), 4_000_000);
    // Quelques octets de trop, moins que la marge du décodeur.
    let frame = compress(&sample(2), 1).unwrap();
    assert!(decompress(&frame, sample(2).len() - 5).is_err());
    // En-tête qui n'annonce pas la taille : la limite tient aussi.
    assert!(decompress(C_STREAM, 1000).is_err());
}

/// Un paquet réseau vient de l'extérieur : abîmé ou fabriqué, il donne une erreur ou des
/// données fausses, jamais une panique ni plus d'octets que la limite. `SE_ZSTD_FUZZ` =
/// nombre d'essais pour une passe longue.
#[test]
fn survives_damaged_frames() {
    let rounds: usize = std::env::var("SE_ZSTD_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    let seed = std::env::var("SE_ZSTD_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let mut rng = Rng(seed);
    let mut frames: Vec<Vec<u8>> = vec![C_DICTIONARY.to_vec()];
    for level in [-5, 1, 3, 9, 19] {
        let mut trained = Compressor::with_dictionary(level, DICTIONARY).unwrap();
        for lines in [1, 4, 40, 400] {
            frames.push(compress(&sample(lines), level).unwrap());
            frames.push(trained.compress(&sample(lines)).unwrap());
        }
    }
    const CAPACITY: usize = 64 * 1024;
    let mut plain = Decompressor::new().unwrap();
    let mut trained = Decompressor::with_dictionary(DICTIONARY).unwrap();
    let mut refused = 0;
    for _ in 0..rounds {
        let mut frame = frames[rng.below(frames.len())].clone();
        for _ in 0..=rng.below(4) {
            let at = rng.below(frame.len());
            match rng.below(6) {
                0 => frame[at] ^= 1 << rng.below(8),
                1 => frame[at] = rng.next() as u8,
                2 => frame[at] = [0, 0xFF, 0x7F, 0x80][rng.below(4)],
                3 => frame.truncate(at.max(1)),
                4 => frame.insert(at, rng.next() as u8),
                _ => {
                    // En-têtes : là où se décident les tailles.
                    let at = rng.below(frame.len().min(24));
                    frame[at] = rng.next() as u8;
                }
            }
        }
        for decoder in [&mut plain, &mut trained] {
            match decoder.decompress(&frame, CAPACITY) {
                Ok(out) => assert!(out.len() <= CAPACITY),
                Err(_) => refused += 1,
            }
        }
        let _ = stream_decode_limited(&frame, CAPACITY);
    }
    assert!(refused > rounds / 4, "{refused} refus sur {rounds}");
    // Le décodeur sert encore après des milliers d'erreurs.
    assert_eq!(
        trained.decompress(C_DICTIONARY, CAPACITY).unwrap(),
        sample(3)
    );
}

fn stream_decode_limited(frame: &[u8], limit: usize) -> std::io::Result<usize> {
    let mut out = Vec::new();
    zstd::Decoder::try_with_buffer(BufReader::new(frame))
        .map_err(|(_, e)| e)?
        .take(limit as u64)
        .read_to_end(&mut out)
}

#[cfg(feature = "zdict_builder")]
#[test]
fn trains_a_useful_dictionary() {
    let samples: Vec<Vec<u8>> = (0..600)
        .map(|i| sample(i + 1).split_off(sample(i).len()))
        .collect();
    let dictionary = zstd::dict::from_samples(&samples, 4096).unwrap();
    assert!(dictionary.len() <= 4096);
    let message = &samples[599];
    let without = compress(message, 1).unwrap();
    let with = Compressor::with_dictionary(1, &dictionary)
        .unwrap()
        .compress(message)
        .unwrap();
    assert!(
        with.len() * 2 < without.len(),
        "{} contre {}",
        with.len(),
        without.len()
    );
    let mut back = Decompressor::with_dictionary(&dictionary).unwrap();
    assert_eq!(&back.decompress(&with, 4096).unwrap(), message);
}
