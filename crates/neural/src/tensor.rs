//! Matrices de poids (`f32` ou `i8`) et couche dense, communes aux mini IA et aux calculs appris.

use crate::math::{BrainRng, dot_f32, dot_i16, quantize_127};

/// Matrice de poids (`rows` sorties × `cols` entrées).
#[derive(Debug, Clone, PartialEq)]
pub enum Matrix {
    /// Flottants 32 bits.
    F32 {
        /// Lignes.
        rows: usize,
        /// Colonnes.
        cols: usize,
        /// Valeurs ligne par ligne.
        data: Vec<f32>,
    },
    /// Entiers 8 bits, une échelle par ligne (valeur = q × échelle).
    I8 {
        /// Lignes.
        rows: usize,
        /// Colonnes.
        cols: usize,
        /// Valeurs quantifiées.
        data: Vec<i8>,
        /// Échelle de chaque ligne.
        scales: Vec<f32>,
        /// Mêmes valeurs élargies en `i16` pour le calcul (SIMD `pmaddwd`, 2× plus rapide
        /// qu'en `i8` sur les processeurs sans SSE4) ; le fichier reste en `i8`.
        wide: Vec<i16>,
    },
}

impl Matrix {
    /// Matrice `i8` (prépare la copie élargie de calcul).
    #[must_use]
    pub fn new_i8(rows: usize, cols: usize, data: Vec<i8>, scales: Vec<f32>) -> Self {
        // Lignes complétées de zéros jusqu'à un multiple de 16 : pas de reste scalaire.
        let stride = cols.next_multiple_of(16).max(16);
        let mut wide = vec![0i16; rows * stride];
        for r in 0..rows {
            for c in 0..cols {
                wide[r * stride + c] = i16::from(data[r * cols + c]);
            }
        }
        Self::I8 {
            rows,
            cols,
            data,
            scales,
            wide,
        }
    }

    /// Lignes.
    #[must_use]
    pub fn rows(&self) -> usize {
        match self {
            Self::F32 { rows, .. } | Self::I8 { rows, .. } => *rows,
        }
    }

    /// Colonnes.
    #[must_use]
    pub fn cols(&self) -> usize {
        match self {
            Self::F32 { cols, .. } | Self::I8 { cols, .. } => *cols,
        }
    }

    /// Quantifie en `i8` (échelle = max |w| / 127 par ligne).
    #[must_use]
    pub fn quantize(&self) -> Self {
        match self {
            Self::I8 { .. } => self.clone(),
            Self::F32 { rows, cols, data } => {
                let mut q = Vec::with_capacity(data.len());
                let mut scales = Vec::with_capacity(*rows);
                for r in 0..*rows {
                    let row = &data[r * cols..(r + 1) * cols];
                    let max = row.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    let s = if max > 0.0 { max / 127.0 } else { 1.0 };
                    scales.push(s);
                    q.extend(
                        row.iter()
                            .map(|v| (v / s).round().clamp(-127.0, 127.0) as i8),
                    );
                }
                Self::new_i8(*rows, *cols, q, scales)
            }
        }
    }

    /// `out[i] = (W · x)[i] + b[i]`.
    pub fn matvec(&self, x: &[f32], b: &[f32], qx: &mut Vec<i16>, out: &mut Vec<f32>) {
        out.clear();
        match self {
            Self::F32 { rows, cols, data } => {
                for r in 0..*rows {
                    out.push(dot_f32(&data[r * cols..(r + 1) * cols], x) + b[r]);
                }
            }
            Self::I8 {
                rows,
                cols,
                scales,
                wide,
                ..
            } => {
                let max = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                if max == 0.0 {
                    out.extend_from_slice(&b[..*rows]);
                    return;
                }
                let sx = max / 127.0;
                let inv = 127.0 / max;
                let stride = cols.next_multiple_of(16).max(16);
                qx.clear();
                qx.extend(x.iter().map(|v| quantize_127(v * inv)));
                qx.resize(stride, 0);
                for ((row, s), bias) in wide.chunks_exact(stride).zip(scales).zip(b).take(*rows) {
                    out.push(dot_i16(row, qx) as f32 * (s * sx) + bias);
                }
            }
        }
    }
}

impl Matrix {
    /// Phase 102 : `n` produits d'un coup (`xs` = `n` lignes de `cols` valeurs, `out` =
    /// `n` lignes de `rows` valeurs). Chaque ligne de poids est lue une seule fois pour
    /// tout le lot (meilleur usage du cache) ; chaque résultat est calculé exactement comme
    /// par `matvec` : bit pour bit identique.
    pub fn matmat(
        &self,
        xs: &[f32],
        n: usize,
        b: &[f32],
        qx: &mut Vec<i16>,
        sx: &mut Vec<f32>,
        out: &mut Vec<f32>,
    ) {
        let (rows, cols) = (self.rows(), self.cols());
        out.clear();
        out.resize(n * rows, 0.0);
        match self {
            Self::F32 { data, .. } => {
                for r in 0..rows {
                    let w = &data[r * cols..(r + 1) * cols];
                    for s in 0..n {
                        out[s * rows + r] = dot_f32(w, &xs[s * cols..(s + 1) * cols]) + b[r];
                    }
                }
            }
            Self::I8 { scales, wide, .. } => {
                let stride = cols.next_multiple_of(16).max(16);
                qx.clear();
                qx.resize(n * stride, 0);
                sx.clear();
                for s in 0..n {
                    let x = &xs[s * cols..(s + 1) * cols];
                    let max = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    if max == 0.0 {
                        sx.push(0.0);
                        continue;
                    }
                    sx.push(max / 127.0);
                    let inv = 127.0 / max;
                    for (q, v) in qx[s * stride..s * stride + cols].iter_mut().zip(x) {
                        *q = quantize_127(v * inv);
                    }
                }
                for (r, ((row, scale), bias)) in wide
                    .chunks_exact(stride)
                    .zip(scales)
                    .zip(b)
                    .take(rows)
                    .enumerate()
                {
                    for s in 0..n {
                        out[s * rows + r] = if sx[s] == 0.0 {
                            *bias
                        } else {
                            dot_i16(row, &qx[s * stride..(s + 1) * stride]) as f32 * (scale * sx[s])
                                + bias
                        };
                    }
                }
            }
        }
    }
}

/// Couche dense.
#[derive(Debug, Clone, PartialEq)]
pub struct Dense {
    /// Poids.
    pub w: Matrix,
    /// Biais (toujours en `f32`).
    pub b: Vec<f32>,
}

impl Dense {
    /// Couche aux poids tirés au hasard, biais nuls.
    #[must_use]
    pub fn random(rng: &mut BrainRng, inputs: usize, outputs: usize) -> Self {
        // Initialisation uniforme de Glorot.
        let limit = (6.0 / (inputs + outputs) as f32).sqrt();
        let data = (0..inputs * outputs)
            .map(|_| rng.signed() * limit)
            .collect();
        Self {
            w: Matrix::F32 {
                rows: outputs,
                cols: inputs,
                data,
            },
            b: vec![0.0; outputs],
        }
    }

    /// Copie aux poids `i8`.
    #[must_use]
    pub fn quantize(&self) -> Self {
        Self {
            w: self.w.quantize(),
            b: self.b.clone(),
        }
    }
}
