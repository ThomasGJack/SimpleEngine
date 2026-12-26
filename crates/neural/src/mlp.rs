//! Réseau dense : couches cachées en `tanh`, sortie sans activation.

use crate::math::{BrainRng, tanh_in_place};
use crate::tensor::{Dense, Matrix};

/// Réseau dense.
#[derive(Debug, Clone, PartialEq)]
pub struct Mlp {
    /// Couches, de l'entrée à la sortie.
    pub layers: Vec<Dense>,
}

/// Mémoire de travail, gardée d'un calcul à l'autre.
#[derive(Debug, Clone, Default)]
pub struct MlpWork {
    a: Vec<f32>,
    b: Vec<f32>,
    q: Vec<i16>,
    s: Vec<f32>,
}

impl Mlp {
    /// Réseau aux poids tirés au hasard. `sizes` : entrée, couches cachées, sortie.
    #[must_use]
    pub fn random(sizes: &[usize], seed: u64) -> Self {
        let mut rng = BrainRng::new(seed);
        let layers = sizes.windows(2);
        Self {
            layers: layers
                .map(|w| Dense::random(&mut rng, w[0], w[1]))
                .collect(),
        }
    }

    /// Tailles : entrée, couches cachées, sortie.
    #[must_use]
    pub fn sizes(&self) -> Vec<usize> {
        let first = self.layers.first().map(|l| l.w.cols());
        first
            .into_iter()
            .chain(self.layers.iter().map(|l| l.w.rows()))
            .collect()
    }

    /// Nombre de poids et de biais.
    #[must_use]
    pub fn count(&self) -> usize {
        let of = |l: &Dense| l.w.rows() * l.w.cols() + l.b.len();
        self.layers.iter().map(of).sum()
    }

    /// Copie aux poids sur 8 bits.
    #[must_use]
    pub fn quantize(&self) -> Self {
        Self {
            layers: self.layers.iter().map(Dense::quantize).collect(),
        }
    }

    /// Calcule `n` exemples rangés dans `x`. Renvoie les sorties, exemple après exemple.
    pub fn run<'a>(&self, x: &[f32], n: usize, work: &'a mut MlpWork) -> &'a [f32] {
        let MlpWork { a, b, q, s } = work;
        a.clear();
        a.extend_from_slice(x);
        for (k, layer) in self.layers.iter().enumerate() {
            layer.w.matmat(a, n, &layer.b, q, s, b);
            if k + 1 < self.layers.len() {
                tanh_in_place(b);
            }
            std::mem::swap(a, b);
        }
        a
    }

    /// Poids et biais `f32` à la suite, couche après couche.
    #[must_use]
    pub fn params(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.count());
        for l in &self.layers {
            match &l.w {
                Matrix::F32 { data, .. } => out.extend_from_slice(data),
                Matrix::I8 {
                    cols, data, scales, ..
                } => out.extend(
                    data.iter()
                        .enumerate()
                        .map(|(i, q)| f32::from(*q) * scales[i / cols]),
                ),
            }
            out.extend_from_slice(&l.b);
        }
        out
    }

    /// Réseau de tailles `sizes` aux poids donnés par [`Self::params`] ; `None` si leur nombre ne
    /// va pas.
    #[must_use]
    pub fn from_params(sizes: &[usize], params: &[f32]) -> Option<Self> {
        let mut rest = params;
        let mut layers = Vec::new();
        for w in sizes.windows(2) {
            let (cols, rows) = (w[0], w[1]);
            let (data, tail) = rest.split_at_checked(rows * cols)?;
            let (b, tail) = tail.split_at_checked(rows)?;
            rest = tail;
            layers.push(Dense {
                w: Matrix::F32 {
                    rows,
                    cols,
                    data: data.to_vec(),
                },
                b: b.to_vec(),
            });
        }
        (rest.is_empty() && !layers.is_empty()).then_some(Self { layers })
    }
}
