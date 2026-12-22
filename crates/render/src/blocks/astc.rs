//! ASTC 4×4 : blocs de 16 octets, lus par les téléphones et tablettes récents.
//!
//! Encodeur maison : une seule partition, extrémités RVB ou RVBA directes, grille de poids
//! 4×4. Six découpages entre précision des poids et précision des couleurs sont essayés par
//! bloc et le meilleur est gardé ; un bloc uni utilise la forme « void extent », exacte à
//! 16 bits. Les normales ont leur propre forme : deux plans de poids, un par canal. Le
//! décodeur CPU lit ces mêmes formes.

use super::{Fit, PixelF, fit_line, least_squares};

/// Une plage de valeurs ASTC : `2^bits`, `3·2^bits` ou `5·2^bits` valeurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Range {
    /// 1 (bits seuls), 3 (trits) ou 5 (quints).
    radix: u32,
    bits: u32,
}

impl Range {
    const fn new(radix: u32, bits: u32) -> Self {
        Self { radix, bits }
    }

    const fn levels(self) -> u32 {
        self.radix << self.bits
    }

    /// Bits occupés par `n` valeurs.
    const fn cost(self, n: u32) -> u32 {
        let packed = match self.radix {
            3 => (8 * n).div_ceil(5),
            5 => (7 * n).div_ceil(3),
            _ => 0,
        };
        n * self.bits + packed
    }
}

/// Plages des couleurs, de la plus fine à la plus grossière : le décodeur prend la première
/// qui tient dans les bits restants.
const COLOR_RANGES: [Range; 14] = [
    Range::new(1, 8),
    Range::new(3, 6),
    Range::new(5, 5),
    Range::new(1, 7),
    Range::new(3, 5),
    Range::new(5, 4),
    Range::new(1, 6),
    Range::new(3, 4),
    Range::new(5, 3),
    Range::new(1, 5),
    Range::new(3, 3),
    Range::new(5, 2),
    Range::new(1, 4),
    Range::new(3, 2),
];

/// Plages des poids essayées, avec leurs bits de mode (R2 R1 R0, H).
const WEIGHT_RANGES: [(Range, u32, u32); 6] = [
    (Range::new(1, 3), 7, 0),
    (Range::new(3, 2), 3, 1),
    (Range::new(1, 4), 4, 1),
    (Range::new(5, 2), 5, 1),
    (Range::new(3, 3), 6, 1),
    (Range::new(1, 5), 7, 1),
];

/// Bits de tête : mode de bloc (11), partitions (2), type d'extrémités (4).
const HEADER_BITS: u32 = 17;

fn color_range(values: u32, weight_bits: u32) -> Option<Range> {
    let left = 128_u32.checked_sub(HEADER_BITS + weight_bits)?;
    COLOR_RANGES.into_iter().find(|r| r.cost(values) <= left)
}

fn replicate(value: u32, bits: u32, to: u32) -> u32 {
    if bits == 0 {
        return 0;
    }
    let mut out = 0;
    let mut filled = 0;
    while filled < to {
        out = (out << bits) | value;
        filled += bits;
    }
    out >> (filled - to)
}

/// Valeur 8 bits de l'indice `v` d'une plage de couleurs.
fn color_value(range: Range, v: u32) -> u32 {
    let low = v & ((1 << range.bits) - 1);
    let d = v >> range.bits;
    if range.radix == 1 {
        return replicate(v, range.bits, 8);
    }
    let bit = |n: u32| (low >> n) & 1;
    let (b, c) = match (range.radix, range.bits) {
        (3, 2) => {
            let b = bit(1);
            ((b << 8) | (b << 4) | (b << 2) | (b << 1), 93)
        }
        (3, 3) => {
            let x = low >> 1;
            ((x << 7) | (x << 2) | x, 44)
        }
        (3, 4) => {
            let x = low >> 1;
            ((x << 6) | x, 22)
        }
        (3, 5) => {
            let x = low >> 1;
            ((x << 5) | (x >> 2), 11)
        }
        (3, 6) => {
            let x = low >> 1;
            ((x << 4) | (x >> 4), 5)
        }
        (5, 2) => {
            let b = bit(1);
            ((b << 8) | (b << 3) | (b << 2), 54)
        }
        (5, 3) => {
            let x = low >> 1;
            ((x << 7) | (x << 1) | (x >> 1), 26)
        }
        (5, 4) => {
            let x = low >> 1;
            ((x << 6) | (x >> 1), 13)
        }
        (5, 5) => {
            let x = low >> 1;
            ((x << 5) | (x >> 3), 6)
        }
        _ => (0, 0),
    };
    let a = if low & 1 == 1 { 0x1FF } else { 0 };
    let t = (d * c + b) ^ a;
    (a & 0x80) | (t >> 2)
}

/// Poids 0 à 64 de l'indice `v` d'une plage de poids.
fn weight_value(range: Range, v: u32) -> u32 {
    let low = v & ((1 << range.bits) - 1);
    let d = v >> range.bits;
    let w = if range.radix == 1 {
        replicate(v, range.bits, 6)
    } else {
        let x = low >> 1;
        let (b, c) = match (range.radix, range.bits) {
            (3, 2) => ((x << 6) | (x << 2) | x, 23),
            (3, 3) => ((x << 5) | x, 11),
            (5, 2) => ((x << 6) | (x << 1), 13),
            _ => (0, 0),
        };
        let a = if low & 1 == 1 { 0x7F } else { 0 };
        let t = (d * c + b) ^ a;
        (a & 0x20) | (t >> 2)
    };
    if w > 32 { w + 1 } else { w }
}

/// Les 5 trits d'un paquet de 8 bits.
fn trits(t: u32) -> [u32; 5] {
    let bit = |v: u32, n: u32| (v >> n) & 1;
    let (c, t4, t3) = if (t >> 2) & 7 == 7 {
        ((((t >> 5) & 7) << 2) | (t & 3), 2, 2)
    } else if (t >> 5) & 3 == 3 {
        (t & 31, 2, bit(t, 7))
    } else {
        (t & 31, bit(t, 7), (t >> 5) & 3)
    };
    let (t2, t1, t0) = if c & 3 == 3 {
        (
            2,
            bit(c, 4),
            (bit(c, 3) << 1) | (bit(c, 2) & !bit(c, 3) & 1),
        )
    } else if (c >> 2) & 3 == 3 {
        (2, 2, c & 3)
    } else {
        (
            bit(c, 4),
            (c >> 2) & 3,
            (bit(c, 1) << 1) | (bit(c, 0) & !bit(c, 1) & 1),
        )
    };
    [t0, t1, t2, t3, t4]
}

/// Les 3 quints d'un paquet de 7 bits.
fn quints(q: u32) -> [u32; 3] {
    let bit = |v: u32, n: u32| (v >> n) & 1;
    if (q >> 1) & 3 == 3 && (q >> 5) & 3 == 0 {
        let q0 = bit(q, 0);
        let q2 = (q0 << 2) | ((bit(q, 4) & !q0 & 1) << 1) | (bit(q, 3) & !q0 & 1);
        return [4, 4, q2];
    }
    let (q2, c) = if (q >> 1) & 3 == 3 {
        (
            4,
            (((q >> 3) & 3) << 3) | ((!(q >> 5) & 3) << 1) | bit(q, 0),
        )
    } else {
        ((q >> 5) & 3, q & 31)
    };
    let (q1, q0) = if c & 7 == 5 {
        (4, (c >> 3) & 3)
    } else {
        ((c >> 3) & 3, c & 7)
    };
    [q0, q1, q2]
}

/// Position des bits de paquet après chaque valeur : (décalage, nombre).
const TRIT_SPLIT: [(u32, u32); 5] = [(0, 2), (2, 2), (4, 1), (5, 2), (7, 1)];
const QUINT_SPLIT: [(u32, u32); 3] = [(0, 3), (3, 2), (5, 2)];

/// Tables et bits d'écriture, calculés une fois.
struct Tables {
    /// Paquet de 8 bits pour 5 trits (base 3).
    trit_pack: [u8; 243],
    /// Paquet de 7 bits pour 3 quints (base 5).
    quint_pack: [u8; 125],
    /// Par plage de couleurs : indice le plus proche de chaque valeur 8 bits.
    color_index: Vec<[u8; 256]>,
    /// Par plage de poids : (poids 0 à 64, indice), par poids croissant.
    weights: Vec<Vec<(u32, u32)>>,
}

fn tables() -> &'static Tables {
    static TABLES: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let mut trit_pack = [0_u8; 243];
        for t in 0..=255_u8 {
            let key = trits(u32::from(t))
                .iter()
                .rev()
                .fold(0, |acc, d| acc * 3 + *d as usize);
            if let Some(slot) = trit_pack.get_mut(key) {
                *slot = t;
            }
        }
        let mut quint_pack = [0_u8; 125];
        for q in 0..128_u8 {
            let key = quints(u32::from(q))
                .iter()
                .rev()
                .fold(0, |acc, d| acc * 5 + *d as usize);
            if let Some(slot) = quint_pack.get_mut(key) {
                *slot = q;
            }
        }
        let color_index = COLOR_RANGES
            .iter()
            .map(|r| {
                let mut out = [0_u8; 256];
                for (want, slot) in (0_u32..).zip(out.iter_mut()) {
                    let best = (0..r.levels())
                        .min_by_key(|v| color_value(*r, *v).abs_diff(want))
                        .unwrap_or(0);
                    *slot = best as u8;
                }
                out
            })
            .collect();
        let weights = WEIGHT_RANGES
            .iter()
            .map(|(r, ..)| {
                let mut list: Vec<(u32, u32)> =
                    (0..r.levels()).map(|v| (weight_value(*r, v), v)).collect();
                list.sort_unstable();
                list
            })
            .collect();
        Tables {
            trit_pack,
            quint_pack,
            color_index,
            weights,
        }
    })
}

/// Écrit une suite de valeurs (« integer sequence encoding ») à partir du bit 0.
fn write_sequence(range: Range, values: &[u32]) -> u128 {
    let t = tables();
    let mut out = 0_u128;
    let mut pos = 0;
    let total = range.cost(values.len() as u32);
    let mut put = |v: u32, bits: u32| {
        out |= u128::from(v & ((1 << bits) - 1)) << pos;
        pos += bits;
    };
    let mask = (1 << range.bits) - 1;
    let (group, split): (usize, &[(u32, u32)]) = match range.radix {
        3 => (5, &TRIT_SPLIT),
        5 => (3, &QUINT_SPLIT),
        _ => (1, &[]),
    };
    for chunk in values.chunks(group) {
        let key = chunk.iter().rev().fold(0, |acc, v| {
            acc * range.radix as usize + (v >> range.bits) as usize
        });
        let packed = match range.radix {
            3 => t.trit_pack.get(key).copied().unwrap_or(0),
            5 => t.quint_pack.get(key).copied().unwrap_or(0),
            _ => 0,
        };
        for (i, v) in chunk.iter().enumerate() {
            put(v & mask, range.bits);
            if let Some((shift, bits)) = split.get(i) {
                put(u32::from(packed) >> shift, *bits);
            }
        }
    }
    // Dernier paquet incomplet : seuls les bits comptés sont gardés (les autres valent 0).
    if total < 128 {
        out &= (1 << total) - 1;
    }
    out
}

fn read_sequence(range: Range, bits: u128, out: &mut [u32]) {
    let total = range.cost(out.len() as u32);
    let bits = if total < 128 {
        bits & ((1 << total) - 1)
    } else {
        bits
    };
    let mut pos = 0;
    let mut take = |n: u32| {
        let v = if pos < 128 {
            ((bits >> pos) & ((1 << n) - 1)) as u32
        } else {
            0
        };
        pos += n;
        v
    };
    let (group, split): (usize, &[(u32, u32)]) = match range.radix {
        3 => (5, &TRIT_SPLIT),
        5 => (3, &QUINT_SPLIT),
        _ => (1, &[]),
    };
    for chunk in out.chunks_mut(group) {
        let mut packed = 0;
        for (i, v) in chunk.iter_mut().enumerate() {
            *v = take(range.bits);
            if let Some((shift, n)) = split.get(i) {
                packed |= take(*n) << shift;
            }
        }
        let digits: [u32; 5] = match range.radix {
            3 => trits(packed),
            5 => {
                let [a, b, c] = quints(packed);
                [a, b, c, 0, 0]
            }
            _ => [0; 5],
        };
        for (v, d) in chunk.iter_mut().zip(digits) {
            *v |= d << range.bits;
        }
    }
}

/// Extrémités d'un bloc → deux couleurs 8 bits (types 8 : RVB, 12 : RVBA).
fn endpoints(values: &[u32; 8], alpha: bool) -> [[u32; 4]; 2] {
    let [r0, r1, g0, g1, b0, b1, a0, a1] = *values;
    let (a0, a1) = if alpha { (a0, a1) } else { (255, 255) };
    if r1 + g1 + b1 >= r0 + g0 + b0 {
        [[r0, g0, b0, a0], [r1, g1, b1, a1]]
    } else {
        let blue = |r: u32, g: u32, b: u32| ((r + b) >> 1, (g + b) >> 1);
        let ((x0, y0), (x1, y1)) = (blue(r1, g1, b1), blue(r0, g0, b0));
        [[x0, y0, b1, a1], [x1, y1, b0, a0]]
    }
}

fn mix(e0: u32, e1: u32, w: u32) -> u32 {
    // Extrémités étendues à 16 bits comme pour une texture sRGB, résultat sur 8 bits.
    let wide = |e: u32| (e << 8) | 0x80;
    ((wide(e0) * (64 - w) + wide(e1) * w + 32) >> 6) >> 8
}

fn solid(color: [u8; 4]) -> [u8; 16] {
    let mut bits = 0xFFFF_FFFF_FFFF_FDFC_u128;
    for (i, c) in color.iter().enumerate() {
        bits |= u128::from(u16::from(*c) * 257) << (64 + 16 * i);
    }
    bits.to_le_bytes()
}

/// Encode 16 pixels RVBA (ligne par ligne) en un bloc ASTC 4×4.
#[must_use]
pub fn encode_astc_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    if block.iter().all(|p| *p == block[0]) {
        return solid(block[0]);
    }
    let t = tables();
    let alpha = block.iter().any(|p| p[3] != 255);
    let count = if alpha { 8 } else { 6 };
    let pixels: [PixelF; 16] = block.map(|p| p.map(f32::from));
    let start = fit_line(&pixels, 255.0);
    let mut best: Option<(f32, u128)> = None;
    for ((range, r, h), weights) in WEIGHT_RANGES.iter().zip(&t.weights) {
        let weight_bits = range.cost(16);
        let Some(colors) = color_range(count, weight_bits) else {
            continue;
        };
        let Some(nearest) = COLOR_RANGES
            .iter()
            .position(|c| *c == colors)
            .and_then(|i| t.color_index.get(i))
        else {
            continue;
        };
        let mut fit: Fit = start;
        for _ in 0..3 {
            let mut index = [0_u32; 8];
            let mut value = [0_u32; 8];
            for c in 0..4 {
                for (e, end) in [fit.lo, fit.hi].iter().enumerate() {
                    let want = end[c].round().clamp(0.0, 255.0) as usize;
                    let i = u32::from(nearest[want]);
                    index[c * 2 + e] = i;
                    value[c * 2 + e] = color_value(colors, i);
                }
            }
            // L'ordre des extrémités choisit la forme : la plus sombre d'abord.
            let sum = |e: usize| value[e] + value[2 + e] + value[4 + e];
            if sum(1) < sum(0) {
                for c in 0..4 {
                    index.swap(c * 2, c * 2 + 1);
                    value.swap(c * 2, c * 2 + 1);
                }
            }
            let [e0, e1] = endpoints(&value, alpha);
            let mut palette = [[0.0_f32; 4]; 32];
            for (slot, (w, _)) in palette.iter_mut().zip(weights) {
                for c in 0..4 {
                    slot[c] = mix(e0[c], e1[c], *w) as f32;
                }
            }
            let mut error = 0.0;
            let mut chosen = [0_u32; 16];
            let mut factors = [0.0_f32; 16];
            for (i, p) in pixels.iter().enumerate() {
                let (k, d) = super::nearest(p, &palette[..weights.len()]);
                error += d;
                let (w, v) = weights.get(k).copied().unwrap_or((0, 0));
                chosen[i] = v;
                factors[i] = w as f32 / 64.0;
            }
            if best.is_none_or(|(e, _)| error < e) {
                // Grille 4×4 : largeur = B + 4, hauteur = A + 2.
                let mode = (r >> 1) | ((r & 1) << 4) | (2 << 5) | (h << 9);
                let cem = if alpha { 12 } else { 8 };
                let mut bits = u128::from(mode) | (cem << 13);
                bits |= write_sequence(colors, &index[..count as usize]) << HEADER_BITS;
                bits |= write_sequence(*range, &chosen).reverse_bits();
                best = Some((error, bits));
            }
            match least_squares(&pixels, &factors, 255.0) {
                Some(next) => fit = next,
                None => break,
            }
        }
    }
    best.map_or_else(|| solid(block[0]), |(_, bits)| bits.to_le_bytes())
}

/// Forme des blocs de normales : poids sur 2 bits, dans deux plans (rouge, vert).
const NORMAL_MODE: u32 = 0b10 | (2 << 5) | (1 << 10);
const NORMAL_WEIGHTS: Range = Range::new(1, 2);
/// Extrémités des normales : la plus fine plage dans les 45 bits restants.
const NORMAL_COLORS: Range = Range::new(5, 5);
/// Place des deux bits qui désignent le canal du second plan (1 : vert).
const NORMAL_PLANE_BIT: u32 = 128 - NORMAL_WEIGHTS.cost(32) - 2;

/// Encode les canaux rouge et vert de 16 pixels (normales) en un bloc ASTC 4×4. Chaque
/// canal a ses extrémités et ses poids : la pente en x ne dépend pas de la pente en y.
#[must_use]
pub fn encode_astc_normal_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    let mut index = [0_u32; 6];
    let mut weights = [0_u32; 32];
    let nearest = COLOR_RANGES
        .iter()
        .position(|c| *c == NORMAL_COLORS)
        .and_then(|i| tables().color_index.get(i));
    let Some(nearest) = nearest else {
        return solid(block[0]);
    };
    for c in 0..2 {
        let values = block.map(|p| u32::from(p[c]));
        let low = values.iter().copied().min().unwrap_or(0);
        let high = values.iter().copied().max().unwrap_or(0);
        // Extrémités : l'intervalle exact, puis resserré ou élargi d'un sixième.
        let reach = ((high - low) / 6).clamp(1, 6);
        let around = |v: u32| v.saturating_sub(reach)..=(v + reach).min(255);
        let mut best = u32::MAX;
        for lo in around(low) {
            for hi in around(high).filter(|hi| *hi >= lo) {
                let (i0, i1) = (nearest[lo as usize], nearest[hi as usize]);
                let e = [i0, i1].map(|i| color_value(NORMAL_COLORS, u32::from(i)));
                if e[1] < e[0] {
                    continue;
                }
                let palette =
                    [0, 1, 2, 3].map(|v| mix(e[0], e[1], weight_value(NORMAL_WEIGHTS, v)));
                let mut error = 0;
                let mut chosen = [0_u32; 16];
                for (v, slot) in values.iter().zip(&mut chosen) {
                    let (k, d) = (0..)
                        .zip(palette)
                        .map(|(k, p)| (k, p.abs_diff(*v).pow(2)))
                        .min_by_key(|(_, d)| *d)
                        .unwrap_or((0, 0));
                    *slot = k;
                    error += d;
                }
                if error < best {
                    best = error;
                    index[c * 2] = u32::from(i0);
                    index[c * 2 + 1] = u32::from(i1);
                    for (i, k) in chosen.into_iter().enumerate() {
                        weights[i * 2 + c] = k;
                    }
                }
            }
        }
    }
    let mut bits = u128::from(NORMAL_MODE) | (8 << 13) | (1 << NORMAL_PLANE_BIT);
    bits |= write_sequence(NORMAL_COLORS, &index) << HEADER_BITS;
    bits |= write_sequence(NORMAL_WEIGHTS, &weights).reverse_bits();
    bits.to_le_bytes()
}

fn decode_normal(bits: u128) -> [[u8; 4]; 16] {
    let mut value = [0_u32; 8];
    read_sequence(NORMAL_COLORS, bits >> HEADER_BITS, &mut value[..6]);
    let [e0, e1] = endpoints(&value.map(|v| color_value(NORMAL_COLORS, v)), false);
    let mut weights = [0_u32; 32];
    read_sequence(NORMAL_WEIGHTS, bits.reverse_bits(), &mut weights);
    let weights = weights.map(|v| weight_value(NORMAL_WEIGHTS, v));
    std::array::from_fn(|i| {
        let w = |c: usize| weights[i * 2 + usize::from(c == 1)];
        [0, 1, 2, 3].map(|c| mix(e0[c], e1[c], w(c)) as u8)
    })
}

/// Décode un bloc ASTC 4×4 écrit par [`encode_astc_block`] ou
/// [`encode_astc_normal_block`].
///
/// # Errors
/// Forme de bloc qui n'est pas produite par notre encodeur.
pub fn decode_astc_block(bytes: &[u8; 16]) -> Result<[[u8; 4]; 16], String> {
    let bits = u128::from_le_bytes(*bytes);
    let mode = (bits & 0x7FF) as u32;
    if mode & 0x1FF == 0x1FC {
        if mode & 0x200 != 0 {
            return Err("bloc ASTC uni en HDR : non pris en charge".to_owned());
        }
        let color = [0, 1, 2, 3].map(|c| ((bits >> (64 + 16 * c + 8)) & 0xFF) as u8);
        return Ok([color; 16]);
    }
    // Bits 11 à 16 : une partition, extrémités RVB.
    let normal =
        mode == NORMAL_MODE && (bits >> 11) & 63 == 8 << 2 && (bits >> NORMAL_PLANE_BIT) & 3 == 1;
    if normal {
        return Ok(decode_normal(bits));
    }
    let r = ((mode & 3) << 1) | ((mode >> 4) & 1);
    let h = (mode >> 9) & 1;
    let range = WEIGHT_RANGES
        .iter()
        .find(|(_, wr, wh)| (*wr, *wh) == (r, h))
        .map(|(range, ..)| *range);
    let cem = ((bits >> 13) & 15) as u32;
    let grid = (mode >> 5) & 0b10_1111 == 2 && (mode >> 2) & 3 == 0;
    let (Some(range), true, 0, 8 | 12) = (range, grid, (bits >> 11) & 3, cem) else {
        return Err(format!(
            "bloc ASTC de mode {mode:#05x} : le décodeur CPU de SimpleEngine ne lit que les \
             blocs 4×4 à une partition écrits par son encodeur"
        ));
    };
    let alpha = cem == 12;
    let count = if alpha { 8 } else { 6 };
    let Some(colors) = color_range(count, range.cost(16)) else {
        return Err("bloc ASTC : plus de place pour les couleurs".to_owned());
    };
    let mut value = [0_u32; 8];
    read_sequence(colors, bits >> HEADER_BITS, &mut value[..count as usize]);
    let value = value.map(|v| color_value(colors, v));
    let [e0, e1] = endpoints(&value, alpha);
    let mut weights = [0_u32; 16];
    read_sequence(range, bits.reverse_bits(), &mut weights);
    Ok(weights.map(|v| {
        let w = weight_value(range, v);
        [0, 1, 2, 3].map(|c| mix(e0[c], e1[c], w) as u8)
    }))
}
