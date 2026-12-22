//! ETC2 et EAC : blocs lus par tous les appareils Android depuis OpenGL ES 3.0.
//!
//! - couleur opaque : 8 octets par bloc (modes individuel, différentiel et plan) ;
//! - couleur avec transparence : 8 octets d'alpha EAC puis 8 octets de couleur ;
//! - normales : deux canaux EAC de 11 bits, 16 octets.
//!
//! Les modes T et H d'ETC2 ne sont ni écrits ni relus.

/// Écarts (petit, grand) de chaque table de luminance ETC.
const MODIFIERS: [[i32; 2]; 8] = [
    [2, 8],
    [5, 17],
    [9, 29],
    [13, 42],
    [18, 60],
    [24, 80],
    [33, 106],
    [47, 183],
];

/// Tables d'écarts EAC.
const EAC: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

/// Écart d'un pixel selon ses deux bits (fort, faible).
fn modifier(table: usize, code: u32) -> i32 {
    let [small, large] = MODIFIERS[table & 7];
    match code & 3 {
        0 => small,
        1 => large,
        2 => -small,
        _ => -large,
    }
}

const fn x4(v: i32) -> i32 {
    (v << 4) | v
}

const fn x5(v: i32) -> i32 {
    (v << 3) | (v >> 2)
}

const fn x6(v: i32) -> i32 {
    (v << 2) | (v >> 4)
}

const fn x7(v: i32) -> i32 {
    (v << 1) | (v >> 6)
}

/// Rang d'un pixel (x, y) dans les bits d'indices : colonne par colonne.
const fn slot(x: usize, y: usize) -> usize {
    x * 4 + y
}

/// Pixels (x, y) d'une moitié de bloc.
fn half(flip: bool, second: bool) -> [(usize, usize); 8] {
    let mut out = [(0, 0); 8];
    for (i, p) in out.iter_mut().enumerate() {
        let (long, short) = (i % 4, i / 4 + if second { 2 } else { 0 });
        *p = if flip { (long, short) } else { (short, long) };
    }
    out
}

/// Meilleure table pour une moitié et une couleur de base : (erreur, table, indices).
fn best_table(
    block: &[[u8; 4]; 16],
    pixels: &[(usize, usize); 8],
    base: [i32; 3],
) -> (i32, usize, u32) {
    let mut best = (i32::MAX, 0, 0);
    for table in 0..8 {
        let mut error = 0;
        let mut bits = 0;
        for &(x, y) in pixels {
            let p = block[y * 4 + x];
            let (mut low, mut pick) = (i32::MAX, 0);
            for code in 0..4 {
                let m = modifier(table, code);
                let e = (0..3)
                    .map(|c| {
                        let d = (base[c] + m).clamp(0, 255) - i32::from(p[c]);
                        d * d
                    })
                    .sum();
                if e < low {
                    (low, pick) = (e, code);
                }
            }
            error += low;
            bits |= ((pick >> 1) << (16 + slot(x, y))) | ((pick & 1) << slot(x, y));
            if error >= best.0 {
                break;
            }
        }
        if error < best.0 {
            best = (error, table, bits);
        }
    }
    best
}

/// Couleurs de base candidates (quantifiées) pour une moitié, de la plus prometteuse à la
/// moins bonne : la moyenne et ses voisines le long de la luminance.
fn bases(block: &[[u8; 4]; 16], pixels: &[(usize, usize); 8], max: i32) -> [[i32; 3]; 5] {
    let mut mean = [0.0_f32; 3];
    let (mut low, mut high) = ([255.0_f32; 3], [0.0_f32; 3]);
    for &(x, y) in pixels {
        for c in 0..3 {
            let v = f32::from(block[y * 4 + x][c]);
            mean[c] += v / 8.0;
            low[c] = low[c].min(v);
            high[c] = high[c].max(v);
        }
    }
    let q = |v: [f32; 3]| v.map(|v| (v * max as f32 / 255.0).round().clamp(0.0, max as f32) as i32);
    let step = 255.0 / max as f32;
    let mid = [0, 1, 2].map(|c| (low[c] + high[c]) * 0.5);
    [
        q(mean),
        q(mid),
        q(mean.map(|v| v + step)),
        q(mean.map(|v| v - step)),
        q([0, 1, 2].map(|c| (mean[c] + mid[c]) * 0.5)),
    ]
}

type Half = (i32, [i32; 3], usize, u32);

fn half_candidates(
    block: &[[u8; 4]; 16],
    pixels: &[(usize, usize); 8],
    max: i32,
    expand: fn(i32) -> i32,
) -> [Half; 5] {
    bases(block, pixels, max).map(|q| {
        let (error, table, bits) = best_table(block, pixels, q.map(expand));
        (error, q, table, bits)
    })
}

fn field(v: i32, at: u32) -> u64 {
    u64::from(v.unsigned_abs()) << at
}

/// Mode plan : dégradé défini par trois couleurs (origine, horizontale, verticale).
fn planar(block: &[[u8; 4]; 16]) -> (i32, u64) {
    let mut corners = [[0_i32; 3]; 3];
    for c in 0..3 {
        // Moindres carrés d'un plan a + b·x + d·y sur la grille 4×4.
        let (mut mean, mut sx, mut sy) = (0.0_f32, 0.0_f32, 0.0_f32);
        for (i, p) in block.iter().enumerate() {
            let v = f32::from(p[c]);
            mean += v / 16.0;
            sx += v * ((i % 4) as f32 - 1.5) / 20.0;
            sy += v * ((i / 4) as f32 - 1.5) / 20.0;
        }
        let origin = mean - 1.5 * (sx + sy);
        let max = if c == 1 { 127.0 } else { 63.0 };
        let q = |v: f32| (v * max / 255.0).round().clamp(0.0, max) as i32;
        corners[0][c] = q(origin);
        corners[1][c] = q(origin + 4.0 * sx);
        corners[2][c] = q(origin + 4.0 * sy);
    }
    let [o, h, v] = corners;
    let mut bits = field(o[0], 57)
        | field(o[1] >> 6, 56)
        | field(o[1] & 63, 49)
        | field(o[2] >> 5, 48)
        | field((o[2] >> 3) & 3, 43)
        | field(o[2] & 7, 39)
        | field(h[0] >> 1, 34)
        | (1 << 33)
        | field(h[0] & 1, 32)
        | field(h[1], 25)
        | field(h[2], 19)
        | field(v[0], 13)
        | field(v[1], 6)
        | field(v[2], 0);
    // Bits libres : rouge et vert ne débordent pas, le bleu déborde (signature du mode).
    let fits = |bits: u64, at: u32| (0..32).contains(&sum5(bits, at));
    if !fits(bits, 59) {
        bits |= 1 << 63;
    }
    if !fits(bits, 51) {
        bits |= 1 << 55;
    }
    for free in 0..16_u64 {
        let tried = bits | ((free & 7) << 45) | ((free >> 3) << 42);
        if !fits(tried, 43) {
            bits = tried;
            break;
        }
    }
    let decoded = decode_planar(bits);
    let error = decoded
        .iter()
        .zip(block)
        .map(|(a, b)| {
            (0..3)
                .map(|c| {
                    let d = i32::from(a[c]) - i32::from(b[c]);
                    d * d
                })
                .sum::<i32>()
        })
        .sum();
    (error, bits)
}

/// Base 5 bits + écart signé 3 bits d'un canal en mode différentiel.
fn sum5(bits: u64, at: u32) -> i32 {
    ((bits >> at) & 31) as i32 + delta(bits, at - 3)
}

fn delta(bits: u64, at: u32) -> i32 {
    let d = ((bits >> at) & 7) as i32;
    if d > 3 { d - 8 } else { d }
}

fn decode_planar(bits: u64) -> [[u8; 4]; 16] {
    let take = |at: u32, n: u32| ((bits >> at) & ((1 << n) - 1)) as i32;
    let o = [
        x6(take(57, 6)),
        x7((take(56, 1) << 6) | take(49, 6)),
        x6((take(48, 1) << 5) | (take(43, 2) << 3) | take(39, 3)),
    ];
    let h = [
        x6((take(34, 5) << 1) | take(32, 1)),
        x7(take(25, 7)),
        x6(take(19, 6)),
    ];
    let v = [x6(take(13, 6)), x7(take(6, 7)), x6(take(0, 6))];
    std::array::from_fn(|i| {
        let (x, y) = ((i % 4) as i32, (i / 4) as i32);
        let c = |c: usize| {
            ((x * (h[c] - o[c]) + y * (v[c] - o[c]) + 4 * o[c] + 2) >> 2).clamp(0, 255) as u8
        };
        [c(0), c(1), c(2), 255]
    })
}

/// Encode les couleurs de 16 pixels (alpha ignoré) en un bloc ETC2 RVB.
#[must_use]
pub fn encode_etc2_rgb_block(block: &[[u8; 4]; 16]) -> [u8; 8] {
    let (mut best, mut out) = planar(block);
    for flip in [false, true] {
        let (a, b) = (half(flip, false), half(flip, true));
        // Individuel : deux couleurs de 4 bits par canal, indépendantes.
        let pick = |list: [Half; 5]| list.into_iter().min_by_key(|h| h.0);
        if let (Some(p), Some(q)) = (
            pick(half_candidates(block, &a, 15, x4)),
            pick(half_candidates(block, &b, 15, x4)),
        ) && p.0 + q.0 < best
        {
            best = p.0 + q.0;
            out = common(flip, &p, &q)
                | field(p.1[0], 60)
                | field(q.1[0], 56)
                | field(p.1[1], 52)
                | field(q.1[1], 48)
                | field(p.1[2], 44)
                | field(q.1[2], 40);
        }
        // Différentiel : 5 bits par canal, la seconde à −4…+3 de la première.
        let first = half_candidates(block, &a, 31, x5);
        let second = half_candidates(block, &b, 31, x5);
        for p in &first {
            for q in &second {
                let d = [0, 1, 2].map(|c| q.1[c] - p.1[c]);
                if p.0 + q.0 < best && d.iter().all(|d| (-4..=3).contains(d)) {
                    best = p.0 + q.0;
                    out = common(flip, p, q)
                        | (1 << 33)
                        | field(p.1[0], 59)
                        | field(d[0] & 7, 56)
                        | field(p.1[1], 51)
                        | field(d[1] & 7, 48)
                        | field(p.1[2], 43)
                        | field(d[2] & 7, 40);
                }
            }
        }
    }
    out.to_be_bytes()
}

/// Bits communs aux deux modes à deux moitiés : tables, sens et indices.
fn common(flip: bool, p: &Half, q: &Half) -> u64 {
    ((p.2 as u64) << 37) | ((q.2 as u64) << 34) | (u64::from(flip) << 32) | u64::from(p.3 | q.3)
}

/// Décode un bloc ETC2 RVB (alpha = 255).
///
/// # Errors
/// Mode T ou H.
pub fn decode_etc2_rgb_block(bytes: &[u8; 8]) -> Result<[[u8; 4]; 16], String> {
    let bits = u64::from_be_bytes(*bytes);
    let flip = (bits >> 32) & 1 == 1;
    let (first, second) = if (bits >> 33) & 1 == 0 {
        let c = |at: u32| x4(((bits >> at) & 15) as i32);
        ([c(60), c(52), c(44)], [c(56), c(48), c(40)])
    } else {
        let base = [59, 51, 43].map(|at| ((bits >> at) & 31) as i32);
        let next = [59, 51, 43].map(|at| sum5(bits, at));
        let ok = |v: i32| (0..32).contains(&v);
        if !ok(next[0]) || !ok(next[1]) {
            return Err(
                "bloc ETC2 en mode T ou H : le décodeur CPU de SimpleEngine ne les lit pas"
                    .to_owned(),
            );
        }
        if !ok(next[2]) {
            return Ok(decode_planar(bits));
        }
        (base.map(x5), next.map(x5))
    };
    let mut out = [[0, 0, 0, 255]; 16];
    for (base, at, second) in [(first, 37, false), (second, 34, true)] {
        let table = ((bits >> at) & 7) as usize;
        for (x, y) in half(flip, second) {
            let s = slot(x, y);
            let code = ((((bits >> (16 + s)) & 1) << 1) | ((bits >> s) & 1)) as u32;
            let m = modifier(table, code);
            for c in 0..3 {
                out[y * 4 + x][c] = (base[c] + m).clamp(0, 255) as u8;
            }
        }
    }
    Ok(out)
}

/// Échelle d'un canal EAC : alpha sur 8 bits, ou canal seul sur 11 bits.
#[derive(Clone, Copy)]
struct EacScale {
    base: i32,
    offset: i32,
    step: i32,
    max: i32,
}

const ALPHA8: EacScale = EacScale {
    base: 1,
    offset: 0,
    step: 1,
    max: 255,
};
const UNORM11: EacScale = EacScale {
    base: 8,
    offset: 4,
    step: 8,
    max: 2047,
};

impl EacScale {
    fn value(self, base: i32, multiplier: i32, delta: i32) -> i32 {
        // Multiplicateur nul : pas de 1/8 en 11 bits, bloc uni en 8 bits.
        let step = if multiplier == 0 && self.step == 8 {
            delta
        } else {
            delta * multiplier * self.step
        };
        (base * self.base + self.offset + step).clamp(0, self.max)
    }
}

fn encode_eac(values: &[i32; 16], scale: EacScale) -> [u8; 8] {
    let low = values.iter().copied().min().unwrap_or(0);
    let high = values.iter().copied().max().unwrap_or(0);
    let mut best = (i64::MAX, 0_u64);
    for (t, table) in EAC.iter().enumerate() {
        let span = (table[7] - table[3]) * scale.step;
        let guess = (high - low + span / 2) / span;
        for multiplier in (guess - 1).max(0)..=(guess + 1).min(15) {
            // La base centre la table sur l'intervalle des valeurs.
            let middle = (table[7] + table[3]) * multiplier * scale.step;
            let center = (low + high - middle) / 2 - scale.offset;
            let around = (center + scale.base / 2).div_euclid(scale.base);
            for base in (around - 1).max(0)..=(around + 1).min(255) {
                let palette = table.map(|d| scale.value(base, multiplier, d));
                let mut error = 0_i64;
                let mut bits = (base as u64) << 56 | (multiplier as u64) << 52 | (t as u64) << 48;
                for (i, v) in values.iter().enumerate() {
                    let (k, d) = (0_u64..)
                        .zip(&palette)
                        .map(|(k, p)| (k, i64::from(p - v)))
                        .min_by_key(|(_, d)| d * d)
                        .unwrap_or((0, 0));
                    error += d * d;
                    bits |= k << (45 - 3 * slot(i % 4, i / 4));
                }
                if error < best.0 {
                    best = (error, bits);
                }
            }
        }
    }
    best.1.to_be_bytes()
}

fn decode_eac(bytes: &[u8; 8], scale: EacScale) -> [i32; 16] {
    let bits = u64::from_be_bytes(*bytes);
    let base = (bits >> 56) as i32;
    let multiplier = ((bits >> 52) & 15) as i32;
    let table = EAC[((bits >> 48) & 15) as usize];
    std::array::from_fn(|i| {
        let k = (bits >> (45 - 3 * slot(i % 4, i / 4))) & 7;
        scale.value(base, multiplier, table[k as usize])
    })
}

/// Encode 16 pixels RVBA en un bloc ETC2 + alpha EAC.
#[must_use]
pub fn encode_etc2_rgba_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    join(
        encode_eac(&block.map(|p| i32::from(p[3])), ALPHA8),
        encode_etc2_rgb_block(block),
    )
}

/// Décode un bloc ETC2 + alpha EAC.
///
/// # Errors
/// Couleur en mode T ou H.
pub fn decode_etc2_rgba_block(bytes: &[u8; 16]) -> Result<[[u8; 4]; 16], String> {
    let (alpha, color) = split(bytes);
    let mut out = decode_etc2_rgb_block(&color)?;
    for (p, a) in out.iter_mut().zip(decode_eac(&alpha, ALPHA8)) {
        p[3] = a as u8;
    }
    Ok(out)
}

/// Encode les canaux rouge et vert (normales) en un bloc EAC 11 bits.
#[must_use]
pub fn encode_eac_rg_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    let wide = |v: u8| (i32::from(v) * 2047 + 127) / 255;
    join(
        encode_eac(&block.map(|p| wide(p[0])), UNORM11),
        encode_eac(&block.map(|p| wide(p[1])), UNORM11),
    )
}

/// Décode un bloc EAC 11 bits à deux canaux (rouge, vert).
#[must_use]
pub fn decode_eac_rg_block(bytes: &[u8; 16]) -> [[u8; 2]; 16] {
    let (r, g) = split(bytes);
    let (r, g) = (decode_eac(&r, UNORM11), decode_eac(&g, UNORM11));
    let narrow = |v: i32| ((v * 255 + 1023) / 2047) as u8;
    std::array::from_fn(|i| [narrow(r[i]), narrow(g[i])])
}

fn join(a: [u8; 8], b: [u8; 8]) -> [u8; 16] {
    let mut out = [0; 16];
    out[..8].copy_from_slice(&a);
    out[8..].copy_from_slice(&b);
    out
}

fn split(bytes: &[u8; 16]) -> ([u8; 8], [u8; 8]) {
    let (mut a, mut b) = ([0; 8], [0; 8]);
    a.copy_from_slice(&bytes[..8]);
    b.copy_from_slice(&bytes[8..]);
    (a, b)
}
