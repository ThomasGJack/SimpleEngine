//! BC5 (normales) et BC6H (couleurs HDR), lus par toutes les cartes graphiques de PC.

use super::{Fit, PixelF, fit_line, least_squares};

/// Poids d'interpolation des indices sur 4 bits.
const WEIGHTS4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// Palette BC4 à 8 valeurs (`r0 > r1`), en 1/7 de niveau pour garder la précision du GPU.
fn palette4(r0: i32, r1: i32) -> [i32; 8] {
    if r0 > r1 {
        std::array::from_fn(|k| match k as i32 {
            0 => 7 * r0,
            1 => 7 * r1,
            k => (8 - k) * r0 + (k - 1) * r1,
        })
    } else {
        // Palette à 6 valeurs + 0 et 255 : relue seulement, sur une base de 1/7 approchée.
        std::array::from_fn(|k| match k as i32 {
            0 => 7 * r0,
            1 => 7 * r1,
            6 => 0,
            7 => 7 * 255,
            k => 7 * ((6 - k) * r0 + (k - 1) * r1) / 5,
        })
    }
}

/// Encode un canal de 16 valeurs en un bloc BC4 (8 octets).
#[must_use]
pub fn encode_bc4_block(values: &[u8; 16]) -> [u8; 8] {
    let v = values.map(i32::from);
    let low = v.iter().copied().min().unwrap_or(0);
    let high = v.iter().copied().max().unwrap_or(0);
    if low == high {
        return [values[0], values[0], 0, 0, 0, 0, 0, 0];
    }
    let mut best = (i64::MAX, 0_i32, 0_i32, 0_u64);
    let span = high - low;
    // Extrémités : l'intervalle exact, puis resserré de 0 à 1/8 de chaque côté.
    let inset = (span / 8).clamp(1, 6);
    for up in 0..=inset {
        for down in 0..=inset {
            let (r0, r1) = (high - up, low + down);
            if r0 <= r1 {
                continue;
            }
            let palette = palette4(r0, r1);
            let mut error = 0_i64;
            let mut bits = 0_u64;
            for (i, value) in v.iter().enumerate() {
                let (k, d) = (0_u64..)
                    .zip(&palette)
                    .map(|(k, p)| (k, i64::from(p - 7 * value)))
                    .min_by_key(|(_, d)| d * d)
                    .unwrap_or((0, 0));
                error += d * d;
                bits |= k << (3 * i);
            }
            if error < best.0 {
                best = (error, r0, r1, bits);
            }
        }
    }
    let (_, r0, r1, bits) = best;
    let mut out = [0; 8];
    out[0] = r0 as u8;
    out[1] = r1 as u8;
    out[2..].copy_from_slice(&bits.to_le_bytes()[..6]);
    out
}

/// Décode un bloc BC4.
#[must_use]
pub fn decode_bc4_block(bytes: &[u8; 8]) -> [u8; 16] {
    let palette = palette4(i32::from(bytes[0]), i32::from(bytes[1]));
    let bits = u64::from_le_bytes(*bytes) >> 16;
    std::array::from_fn(|i| ((palette[((bits >> (3 * i)) & 7) as usize] + 3) / 7) as u8)
}

/// Encode les canaux rouge et vert de 16 pixels (normales) en un bloc BC5.
#[must_use]
pub fn encode_bc5_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    let mut out = [0; 16];
    out[..8].copy_from_slice(&encode_bc4_block(&block.map(|p| p[0])));
    out[8..].copy_from_slice(&encode_bc4_block(&block.map(|p| p[1])));
    out
}

/// Décode un bloc BC5 (rouge, vert).
#[must_use]
pub fn decode_bc5_block(bytes: &[u8; 16]) -> [[u8; 2]; 16] {
    let (mut a, mut b) = ([0; 8], [0; 8]);
    a.copy_from_slice(&bytes[..8]);
    b.copy_from_slice(&bytes[8..]);
    let (r, g) = (decode_bc4_block(&a), decode_bc4_block(&b));
    std::array::from_fn(|i| [r[i], g[i]])
}

/// Plus grand demi-flottant fini.
pub const HALF_MAX: u32 = 0x7BFF;

/// Extrémité 10 bits → valeur 16 bits.
const fn unquantize10(v: u32) -> u32 {
    match v {
        0 => 0,
        1023 => 0xFFFF,
        v => ((v << 16) + 0x8000) >> 10,
    }
}

/// Valeur 16 bits interpolée → demi-flottant.
const fn finish(v: u32) -> u32 {
    (v * 31) >> 6
}

fn quantize10(half: f32) -> u32 {
    // Inverse approché de `finish(unquantize10(q))`, corrigé sur les voisins.
    let guess = (half * 64.0 / 31.0 / 64.0 - 0.5).round().clamp(0.0, 1023.0) as u32;
    let error = |q: u32| (finish(unquantize10(q)) as f32 - half).abs();
    (guess.saturating_sub(1)..=(guess + 1).min(1023))
        .min_by(|a, b| error(*a).total_cmp(&error(*b)))
        .unwrap_or(guess)
}

/// Essai du BC6H : erreur, extrémités sur 10 bits, indices.
type Bc6hCandidate = (f32, [u32; 3], [u32; 3], [u32; 16]);

/// Encode 16 couleurs HDR (demi-flottants positifs, en bits) en un bloc BC6H non signé :
/// une région, extrémités directes de 10 bits, 16 poids.
///
/// L'interpolation se fait sur les bits du demi-flottant, donc à peu près en logarithme :
/// l'erreur relative reste la même dans les ombres et dans le soleil.
#[must_use]
pub fn encode_bc6h_block(block: &[[u16; 3]; 16]) -> [u8; 16] {
    let pixels: [PixelF; 16] = block.map(|p| {
        let c = |v: u16| u32::from(v).min(HALF_MAX) as f32;
        [c(p[0]), c(p[1]), c(p[2]), 0.0]
    });
    let mut fit: Fit = fit_line(&pixels, HALF_MAX as f32);
    let mut best: Option<Bc6hCandidate> = None;
    for _ in 0..4 {
        let q0 = [0, 1, 2].map(|c| quantize10(fit.lo[c]));
        let q1 = [0, 1, 2].map(|c| quantize10(fit.hi[c]));
        let palette = palette6h(q0, q1).map(|p| [p[0] as f32, p[1] as f32, p[2] as f32, 0.0]);
        let mut error = 0.0;
        let mut index = [0_u32; 16];
        let mut factors = [0.0_f32; 16];
        for (i, p) in pixels.iter().enumerate() {
            let (k, d) = super::nearest(p, &palette);
            error += d;
            index[i] = k as u32;
            factors[i] = WEIGHTS4[k] as f32 / 64.0;
        }
        if best.as_ref().is_none_or(|b| error < b.0) {
            best = Some((error, q0, q1, index));
        }
        match least_squares(&pixels, &factors, HALF_MAX as f32) {
            Some(next) => fit = next,
            None => break,
        }
    }
    let Some((_, mut q0, mut q1, mut index)) = best else {
        return [0; 16];
    };
    // Le premier indice n'a que 3 bits.
    if index[0] >= 8 {
        std::mem::swap(&mut q0, &mut q1);
        index = index.map(|i| 15 - i);
    }
    let mut bits = 0b00011_u128;
    let mut at = 5;
    for v in q0.into_iter().chain(q1) {
        bits |= u128::from(v) << at;
        at += 10;
    }
    for (i, v) in index.into_iter().enumerate() {
        bits |= u128::from(v) << at;
        at += if i == 0 { 3 } else { 4 };
    }
    bits.to_le_bytes()
}

fn palette6h(q0: [u32; 3], q1: [u32; 3]) -> [[u32; 3]; 16] {
    WEIGHTS4.map(|w| {
        [0, 1, 2].map(|c| {
            let (a, b) = (unquantize10(q0[c]), unquantize10(q1[c]));
            finish((a * (64 - w) + b * w + 32) >> 6)
        })
    })
}

/// Décode un bloc BC6H écrit par [`encode_bc6h_block`] en demi-flottants (bits).
///
/// # Errors
/// Autre mode BC6H.
pub fn decode_bc6h_block(bytes: &[u8; 16]) -> Result<[[u16; 3]; 16], String> {
    let bits = u128::from_le_bytes(*bytes);
    if bits & 31 != 0b00011 {
        return Err(format!(
            "bloc BC6H de mode {:#04x} : le décodeur CPU de SimpleEngine ne lit que le mode à \
             une région écrit par son encodeur",
            bits & 31
        ));
    }
    let take = |at: usize, n: u32| ((bits >> at) & ((1 << n) - 1)) as u32;
    let q = |first: usize| [0, 1, 2].map(|c| take(first + 10 * c, 10));
    let palette = palette6h(q(5), q(35));
    Ok(std::array::from_fn(|i| {
        let k = if i == 0 {
            take(65, 3)
        } else {
            take(64 + 4 * i, 4)
        };
        palette[k as usize].map(|v| v as u16)
    }))
}
