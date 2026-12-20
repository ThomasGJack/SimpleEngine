//! Mathématiques déterministes : mêmes bits sur toutes les machines.
//!
//! Les fonctions de la bibliothèque standard (`tanh`, `exp`, `sin`) peuvent différer d'un
//! système à l'autre au dernier bit ; on utilise donc des approximations faites uniquement
//! d'additions, de multiplications et de divisions (IEEE 754, sans FMA implicite en Rust).

/// Tangente hyperbolique déterministe (voir [`tanh_pade`]).
#[inline]
#[must_use]
pub fn tanh(x: f32) -> f32 {
    tanh_pade(x)
}

/// Tangente hyperbolique sur place pour toute une couche : Padé 7/6 sans branche
/// (vectorisée par le compilateur, 4 valeurs à la fois même en SSE2), erreur < 1e-4.
/// Mêmes bits que [`tanh_pade`].
pub fn tanh_in_place(v: &mut [f32]) {
    for x in v {
        *x = tanh_pade(*x);
    }
}

/// Tangente hyperbolique approchée (Padé 7/6, bornée à ±1) — erreur < 1e-4.
#[must_use]
#[inline]
pub fn tanh_pade(x: f32) -> f32 {
    // Au-delà de ±4,97 la fraction vaut 1 à 1e-6 près : on borne l'entrée puis la sortie.
    let x = x.clamp(-4.97, 4.97);
    let x2 = x * x;
    let num = x * (135_135.0 + x2 * (17_325.0 + x2 * (378.0 + x2)));
    let den = 135_135.0 + x2 * (62_370.0 + x2 * (3_150.0 + x2 * 28.0));
    (num / den).clamp(-1.0, 1.0)
}

/// Sigmoïde déterministe.
#[must_use]
pub fn sigmoid(x: f32) -> f32 {
    0.5 * (tanh(0.5 * x) + 1.0)
}

/// Partie entière inférieure sans appel à `floorf` (absent des processeurs sans SSE4.1),
/// pour |x| < 2³¹.
#[inline]
#[must_use]
pub fn floor_fast(x: f32) -> f32 {
    let t = x as i32 as f32;
    if t > x { t - 1.0 } else { t }
}

/// Sinus approché sur un tour (`phase` dans [0, 1[) — erreur < 1e-3.
#[must_use]
pub fn sin_turn(phase: f32) -> f32 {
    // Ramène dans [-0,5, 0,5[ puis parabole de Bhaskara raffinée.
    let mut p = phase - floor_fast(phase);
    if p >= 0.5 {
        p -= 1.0;
    }
    let x = p * 2.0; // [-1, 1[ : demi-tours
    let y = 4.0 * x * (1.0 - x.abs());
    0.225 * (y * y.abs() - y) + y
}

/// Arrondi à l'entier le plus proche (moitiés loin de zéro), borné à ±127, sans appel à
/// `roundf` (absent des processeurs sans SSE4.1) : même résultat partout.
#[inline]
#[must_use]
pub fn quantize_127(v: f32) -> i16 {
    let r = v + 0.5f32.copysign(v);
    (r as i32).clamp(-127, 127) as i16
}

/// Hasard déterministe (SplitMix64), pour initialiser les poids.
#[derive(Debug, Clone)]
pub struct BrainRng(u64);

impl BrainRng {
    /// Générateur à partir d'une graine.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    /// Prochain entier 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Flottant uniforme dans [-1, 1[.
    pub fn signed(&mut self) -> f32 {
        // 24 bits de mantisse : exact en f32.
        let v = (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32;
        v * 2.0 - 1.0
    }
}

/// Produit scalaire déterministe en `f32` : 8 accumulateurs dans un ordre fixe
/// (vectorisable par le compilateur, mêmes bits à chaque appel).
#[must_use]
pub fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let mut acc = [0.0f32; 8];
    let chunks = n / 8;
    for c in 0..chunks {
        let i = c * 8;
        let (x, y) = (&a[i..i + 8], &b[i..i + 8]);
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    let mut tail = 0.0f32;
    for i in chunks * 8..n {
        tail += a[i] * b[i];
    }
    ((acc[0] + acc[1]) + (acc[2] + acc[3])) + ((acc[4] + acc[5]) + (acc[6] + acc[7])) + tail
}

/// Produit scalaire entier `i8 × i8 → i32` (exact, donc déterministe partout).
#[must_use]
pub fn dot_i8(a: &[i8], b: &[i8]) -> i32 {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let mut acc = [0i32; 16];
    let chunks = n / 16;
    for c in 0..chunks {
        let i = c * 16;
        let (x, y) = (&a[i..i + 16], &b[i..i + 16]);
        // Produit en i16 (127 × 127 tient sans débordement) : SIMD même sans SSE4.
        for k in 0..16 {
            acc[k] += i32::from(i16::from(x[k]) * i16::from(y[k]));
        }
    }
    let mut sum: i32 = acc.iter().sum();
    for i in chunks * 16..n {
        sum += i32::from(a[i]) * i32::from(b[i]);
    }
    sum
}

/// Produit scalaire entier `i16 × i16 → i32` (valeurs dans ±127 : exact). Le motif
/// « produit élargi puis somme » devient l'instruction SSE2 `pmaddwd`.
#[must_use]
#[inline]
pub fn dot_i16(a: &[i16], b: &[i16]) -> i32 {
    let mut acc = [0i32; 16];
    let mut ca = a.chunks_exact(16);
    let mut cb = b.chunks_exact(16);
    for (x, y) in (&mut ca).zip(&mut cb) {
        for k in 0..16 {
            acc[k] += i32::from(x[k]) * i32::from(y[k]);
        }
    }
    let mut sum: i32 = acc.iter().sum();
    for (x, y) in ca.remainder().iter().zip(cb.remainder()) {
        sum += i32::from(*x) * i32::from(*y);
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tanh_close_to_std() {
        let mut x = -6.0f32;
        while x < 6.0 {
            assert!((tanh(x) - x.tanh()).abs() < 2e-4, "x = {x}");
            x += 0.01;
        }
    }

    #[test]
    fn sin_close_to_std() {
        let mut p = -1.0f32;
        while p < 2.0 {
            let s = (p * std::f32::consts::TAU).sin();
            assert!((sin_turn(p) - s).abs() < 1.5e-3, "p = {p}");
            p += 0.001;
        }
    }

    #[test]
    fn dots_match_naive() {
        let a: Vec<f32> = (0..37).map(|i| i as f32 * 0.1).collect();
        let b: Vec<f32> = (0..37).map(|i| 1.0 - i as f32 * 0.05).collect();
        let naive: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
        assert!((dot_f32(&a, &b) - naive).abs() < 1e-3);
        let c: Vec<i8> = (0..37).map(|i| (i * 7 % 255 - 127) as i8).collect();
        let naive: i32 = c.iter().map(|&x| i32::from(x) * i32::from(x)).sum();
        assert_eq!(dot_i8(&c, &c), naive);
        let w: Vec<i16> = c.iter().map(|&x| i16::from(x)).collect();
        assert_eq!(dot_i16(&w, &w), naive);
    }
}
