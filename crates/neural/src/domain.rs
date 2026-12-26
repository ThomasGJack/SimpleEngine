//! Ce que le réseau a déjà vu : hors de là, on ne le croit pas.

use crate::examples::Examples;

/// Bornes des entrées rencontrées à l'apprentissage (entrées mises à l'échelle).
///
/// Une situation étrangère sort des bornes par beaucoup d'entrées ou de loin : la somme des
/// carrés de ces sorties est comparée à celle des exemples jamais appris. Une addition et deux
/// comparaisons par entrée, bien moins que le réseau.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Domain {
    /// Plus petite valeur ordinaire de chaque entrée.
    pub low: Vec<f32>,
    /// Plus grande valeur ordinaire de chaque entrée.
    pub high: Vec<f32>,
    /// Étrangeté au-delà de laquelle le calcul exact reprend.
    pub limit: f32,
}

impl Domain {
    /// Bornes qui contiennent, entrée par entrée, la part `keep` des exemples ; la limite est
    /// l'étrangeté que la même part des exemples ne dépasse pas, élargie de `margin`.
    #[must_use]
    pub fn of(scaled: &Examples, keep: f32, margin: f32) -> Self {
        let n = scaled.len();
        if n == 0 {
            return Self::default();
        }
        let cut = ((1.0 - keep) * 0.5 * (n - 1) as f32) as usize;
        let mut column = Vec::with_capacity(n);
        let mut out = Self::default();
        for k in 0..scaled.inputs {
            column.clear();
            column.extend((0..n).map(|i| scaled.seen(i)[k]));
            column.sort_unstable_by(f32::total_cmp);
            out.low.push(column[cut]);
            out.high.push(column[n - 1 - cut]);
        }
        let mut all: Vec<f32> = (0..n).map(|i| out.strangeness(scaled.seen(i))).collect();
        all.sort_unstable_by(f32::total_cmp);
        out.limit = all[((n - 1) as f32 * keep) as usize] * margin + 1e-3;
        out
    }

    /// Étrangeté de l'entrée `x` : 0 tant que tout reste dans les bornes.
    #[must_use]
    pub fn strangeness(&self, x: &[f32]) -> f32 {
        let mut sums = [0.0f32; 8];
        let out = |x: f32, low: f32, high: f32| {
            let over = (low - x).max(x - high).max(0.0);
            over * over
        };
        let (xs, tail) = x.as_chunks::<8>();
        let (lows, low_tail) = self.low.as_chunks::<8>();
        let (highs, high_tail) = self.high.as_chunks::<8>();
        for ((x, low), high) in xs.iter().zip(lows).zip(highs) {
            for k in 0..8 {
                sums[k] += out(x[k], low[k], high[k]);
            }
        }
        let rest: f32 = (tail.iter().zip(low_tail).zip(high_tail))
            .map(|((x, l), h)| out(*x, *l, *h))
            .sum();
        sums.iter().sum::<f32>() + rest
    }

    /// `true` si le réseau connaît ce genre de situation. Faux pour une valeur qui n'est pas un
    /// nombre.
    #[must_use]
    pub fn knows(&self, x: &[f32]) -> bool {
        x.iter().sum::<f32>().is_finite() && self.strangeness(x) <= self.limit
    }
}
