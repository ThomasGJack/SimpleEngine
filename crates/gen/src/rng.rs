//! Générateur pseudo-aléatoire déterministe (même graine = même résultat sur toutes les
//! machines), sans dépendance.

/// `SplitMix64`.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// Générateur de graine `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    /// Graine dérivée d'un texte (FNV-1a).
    #[must_use]
    pub fn seed_from(text: &str) -> u64 {
        text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// Entier suivant.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Réel dans [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Réel dans [lo, hi).
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    /// Entier dans [0, n).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }
}

/// Bruit de valeur 2D lissé, dans [0, 1], périodique sur `period`.
#[must_use]
pub fn value_noise(x: f32, y: f32, seed: u64, period: u32) -> f32 {
    let hash = |ix: i64, iy: i64| -> f32 {
        let p = i64::from(period.max(1));
        let (ix, iy) = (ix.rem_euclid(p), iy.rem_euclid(p));
        let mut r = Rng::new(
            seed ^ (ix as u64).wrapping_mul(73_856_093) ^ (iy as u64).wrapping_mul(19_349_663),
        );
        r.unit()
    };
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (ix, iy) = (x0 as i64, y0 as i64);
    let a = hash(ix, iy);
    let b = hash(ix + 1, iy);
    let c = hash(ix, iy + 1);
    let d = hash(ix + 1, iy + 1);
    let top = a + (b - a) * s(fx);
    let bottom = c + (d - c) * s(fx);
    top + (bottom - top) * s(fy)
}

/// Bruit fractal (4 octaves), dans [0, 1].
#[must_use]
pub fn fbm(x: f32, y: f32, seed: u64, period: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for o in 0..4u32 {
        sum += amp
            * value_noise(
                x * freq,
                y * freq,
                seed.wrapping_add(u64::from(o)),
                period * (1 << o),
            );
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}
