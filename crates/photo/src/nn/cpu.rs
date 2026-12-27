//! Calcul sur le processeur, sur tous les cœurs : la référence, et le secours sans carte
//! graphique.

use std::sync::Arc;

use nalgebra::{DMatrixView, DMatrixViewMut, Dyn};
use rayon::prelude::*;

use super::{Act, Compute, Heads};
use crate::PhotoError;

/// Tableau de nombres en mémoire centrale.
#[derive(Debug, Clone, Default)]
pub struct Array {
    /// Dimensions.
    pub shape: Vec<usize>,
    /// Nombres, dernière dimension d'abord.
    pub data: Arc<Vec<f32>>,
}

impl Array {
    /// Nouveau tableau.
    #[must_use]
    pub fn new(shape: &[usize], data: Vec<f32>) -> Self {
        debug_assert_eq!(shape.iter().product::<usize>(), data.len());
        Self {
            shape: shape.to_vec(),
            data: Arc::new(data),
        }
    }

    /// `[n, c]` : la dernière dimension et le reste.
    fn rows(&self) -> (usize, usize) {
        let c = self.shape.last().copied().unwrap_or(1).max(1);
        (self.data.len() / c, c)
    }

    /// `[c, h, w]`.
    fn image(&self) -> [usize; 3] {
        match *self.shape.as_slice() {
            [c, h, w] => [c, h, w],
            _ => [self.shape[0], 1, self.data.len() / self.shape[0].max(1)],
        }
    }
}

/// Matrice vue dans un tableau : pas entre lignes, pas entre colonnes.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    data: &'a [f32],
    rs: usize,
    cs: usize,
}

pub(crate) const fn by_rows(data: &[f32], cols: usize) -> View<'_> {
    View {
        data,
        rs: cols,
        cs: 1,
    }
}

pub(crate) const fn by_cols(data: &[f32], rows: usize) -> View<'_> {
    View {
        data,
        rs: 1,
        cs: rows,
    }
}

/// `out = beta·out + a·b`, avec `out [m, n]` rangé par lignes (ou par colonnes si `t`).
pub(crate) fn product(
    out: &mut [f32],
    t: bool,
    [m, k, n]: [usize; 3],
    a: View<'_>,
    b: View<'_>,
    beta: f32,
) {
    if m == 0 || n == 0 {
        return;
    }
    let (rs, cs) = if t { (1, m) } else { (n, 1) };
    // En dessous de six lignes ou colonnes, nalgebra 0.35 prend un autre chemin, qui écrit hors
    // d'une vue à pas quelconque (trouvé par le test ci-dessous) : on le fait nous-mêmes.
    if m < 6 || n < 6 || k < 6 {
        for i in 0..m {
            for j in 0..n {
                let s: f32 = (0..k)
                    .map(|x| a.data[i * a.rs + x * a.cs] * b.data[x * b.rs + j * b.cs])
                    .sum();
                let o = &mut out[i * rs + j * cs];
                *o = if beta == 0.0 { s } else { beta * *o + s };
            }
        }
        return;
    }
    let a =
        DMatrixView::from_slice_with_strides_generic(a.data, Dyn(m), Dyn(k), Dyn(a.rs), Dyn(a.cs));
    let b =
        DMatrixView::from_slice_with_strides_generic(b.data, Dyn(k), Dyn(n), Dyn(b.rs), Dyn(b.cs));
    DMatrixViewMut::from_slice_with_strides_generic(out, Dyn(m), Dyn(n), Dyn(rs), Dyn(cs))
        .gemm(1.0, &a, &b, beta);
}

/// Fonction d'erreur, à 1,5·10⁻⁷ près (Abramowitz et Stegun, 7.1.26).
fn erf(x: f32) -> f32 {
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * a);
    let p = t
        * (0.254_829_6
            + t * (-0.284_496_72 + t * (1.421_413_8 + t * (-1.453_152 + t * 1.061_405_4))));
    (1.0 - p * (-a * a).exp()).copysign(x)
}

fn gelu(x: f32) -> f32 {
    0.5 * x * (1.0 + erf(x * std::f32::consts::FRAC_1_SQRT_2))
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

impl Act {
    pub(crate) fn eval(self, x: f32) -> f32 {
        match self {
            Self::Relu => x.max(0.0),
            Self::Gelu => gelu(x),
            Self::GeluTanh => 0.5 * x * (1.0 + (0.797_884_6 * (x + 0.044_715 * x * x * x)).tanh()),
            Self::Silu => x * sigmoid(x),
            Self::Sigmoid => sigmoid(x),
        }
    }
}

fn softmax(row: &mut [f32]) {
    let max = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for v in row.iter_mut() {
        *v = (*v - max).exp();
        sum += *v;
    }
    for v in row {
        *v /= sum;
    }
}

/// Calcul sur le processeur.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cpu;

/// Nombre de morceaux d'un travail réparti.
fn pieces(n: usize) -> usize {
    n.div_ceil(rayon::current_num_threads() * 2).max(1)
}

/// Convolution générale : `patch(y, x, colonne)` remplit les `c·k²` valeurs vues par un pixel.
fn conv_with(
    [h, w]: [usize; 2],
    weight: &Array,
    bias: Option<&Array>,
    patch: impl Fn(usize, usize, &mut [f32]) + Sync,
) -> Array {
    let o = weight.shape[0];
    let ckk = weight.data.len() / o;
    // Un paquet de lignes par tâche, borné pour que les valeurs vues tiennent dans le cache.
    let lines = (16_384 / (w * ckk / 64).max(1)).clamp(1, 16).min(h);
    let tiles: Vec<Vec<f32>> = (0..h.div_ceil(lines))
        .into_par_iter()
        .map(|t| {
            let (y0, y1) = (t * lines, ((t + 1) * lines).min(h));
            let n = (y1 - y0) * w;
            let mut seen = vec![0f32; n * ckk];
            for (i, col) in seen.chunks_exact_mut(ckk).enumerate() {
                patch(y0 + i / w, i % w, col);
            }
            let mut out = vec![0f32; n * o];
            product(
                &mut out,
                false,
                [o, ckk, n],
                by_rows(&weight.data, ckk),
                by_cols(&seen, ckk),
                0.0,
            );
            out
        })
        .collect();
    let mut data = vec![0f32; o * h * w];
    data.par_chunks_exact_mut(h * w)
        .enumerate()
        .for_each(|(c, plane)| {
            let mut at = 0;
            for tile in &tiles {
                let n = tile.len() / o;
                plane[at..at + n].copy_from_slice(&tile[c * n..(c + 1) * n]);
                at += n;
            }
            if let Some(b) = bias {
                for v in plane {
                    *v += b.data[c];
                }
            }
        });
    Array::new(&[o, h, w], data)
}

impl Compute for Cpu {
    type T = Array;

    fn upload(&self, shape: &[usize], data: Vec<f32>) -> Result<Array, PhotoError> {
        Ok(Array::new(shape, data))
    }

    fn download(&self, x: &Array) -> Result<Vec<f32>, PhotoError> {
        Ok(x.data.as_ref().clone())
    }

    fn shape<'a>(&self, x: &'a Array) -> &'a [usize] {
        &x.shape
    }

    fn reshape(&self, x: Array, shape: &[usize]) -> Array {
        debug_assert_eq!(shape.iter().product::<usize>(), x.data.len());
        Array {
            shape: shape.to_vec(),
            data: x.data,
        }
    }

    fn linear(&self, x: &Array, w: &Array, b: Option<&Array>) -> Array {
        let (n, c) = x.rows();
        let o = w.shape[0];
        let step = pieces(n);
        let mut out = vec![0f32; n * o];
        out.par_chunks_mut(step * o)
            .zip(x.data.par_chunks(step * c))
            .for_each(|(out, x)| {
                let n = x.len() / c;
                // Vu par colonnes : sortie [o, n] = w [o, c] · x [c, n].
                product(
                    out,
                    true,
                    [o, c, n],
                    by_rows(&w.data, c),
                    by_cols(x, c),
                    0.0,
                );
                if let Some(b) = b {
                    for row in out.chunks_exact_mut(o) {
                        for (v, b) in row.iter_mut().zip(b.data.iter()) {
                            *v += b;
                        }
                    }
                }
            });
        Array::new(&[n, o], out)
    }

    fn layer_norm(&self, x: &Array, scale: &Array, bias: &Array, eps: f32) -> Array {
        let (_, c) = x.rows();
        let mut out = x.data.as_ref().clone();
        out.par_chunks_mut(c).with_min_len(16).for_each(|row| {
            let mean = row.iter().sum::<f32>() / c as f32;
            let var = row.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / c as f32;
            let k = 1.0 / (var + eps).sqrt();
            for ((v, s), b) in row.iter_mut().zip(scale.data.iter()).zip(bias.data.iter()) {
                *v = (*v - mean) * k * s + b;
            }
        });
        Array::new(&x.shape, out)
    }

    fn attention(&self, q: &Array, k: &Array, v: &Array, h: Heads<'_, Array>) -> Array {
        let (qn, c) = q.rows();
        let (kn, _) = k.rows();
        let (n, m, d) = (qn / h.batch, kn / h.batch, c / h.heads);
        let scale = 1.0 / (d as f32).sqrt();
        // Lignes traitées ensemble : borne la mémoire des scores.
        const ROWS: usize = 256;
        let jobs: Vec<(usize, usize, usize)> = (0..h.batch)
            .flat_map(|b| (0..n).step_by(ROWS).map(move |r| (b, r)))
            .flat_map(|(b, r)| (0..h.heads).map(move |t| (b, r, t)))
            .collect();
        let parts: Vec<Vec<f32>> = jobs
            .par_iter()
            .map(|&(b, r, t)| {
                let rows = ROWS.min(n - r);
                let mut score = vec![0f32; rows * m];
                product(
                    &mut score,
                    false,
                    [rows, d, m],
                    by_rows(&q.data[(b * n + r) * c + t * d..], c),
                    View {
                        data: &k.data[b * m * c + t * d..],
                        rs: 1,
                        cs: c,
                    },
                    0.0,
                );
                let bias = h.bias.map(|(table, kinds)| {
                    let at = (kinds[b] as usize * h.heads + t) * n * m + r * m;
                    &table.data[at..at + rows * m]
                });
                for (i, row) in score.chunks_exact_mut(m).enumerate() {
                    for v in row.iter_mut() {
                        *v *= scale;
                    }
                    if let Some(bias) = bias {
                        for (v, b) in row.iter_mut().zip(&bias[i * m..]) {
                            *v += b;
                        }
                    }
                    softmax(row);
                }
                let mut out = vec![0f32; rows * d];
                product(
                    &mut out,
                    false,
                    [rows, m, d],
                    by_rows(&score, m),
                    by_rows(&v.data[b * m * c + t * d..], c),
                    0.0,
                );
                out
            })
            .collect();
        let mut out = vec![0f32; qn * c];
        for (&(b, r, t), part) in jobs.iter().zip(&parts) {
            for (i, row) in part.chunks_exact(d).enumerate() {
                let at = (b * n + r + i) * c + t * d;
                out[at..at + d].copy_from_slice(row);
            }
        }
        Array::new(&[qn, c], out)
    }

    fn act(&self, x: &Array, act: Act) -> Array {
        let data = x
            .data
            .par_iter()
            .with_min_len(4096)
            .map(|&v| act.eval(v))
            .collect();
        Array::new(&x.shape, data)
    }

    fn geglu(&self, x: &Array) -> Array {
        let (n, c) = x.rows();
        let half = c / 2;
        let mut out = vec![0f32; n * half];
        out.par_chunks_mut(half)
            .zip(x.data.par_chunks(c))
            .for_each(|(o, x)| {
                for (i, o) in o.iter_mut().enumerate() {
                    *o = x[i] * gelu(x[half + i]);
                }
            });
        Array::new(&[n, half], out)
    }

    fn add(&self, a: &Array, b: &Array) -> Array {
        let data = a
            .data
            .par_iter()
            .with_min_len(16_384)
            .zip(b.data.par_iter())
            .map(|(a, b)| a + b)
            .collect();
        Array::new(&a.shape, data)
    }

    fn mask(&self, x: &Array, m: &Array) -> Array {
        let mut out = x.data.as_ref().clone();
        out.par_chunks_mut(m.data.len()).for_each(|plane| {
            for (v, m) in plane.iter_mut().zip(m.data.iter()) {
                *v *= m;
            }
        });
        Array::new(&x.shape, out)
    }

    fn affine(&self, x: &Array, scale: &Array, bias: &Array) -> Array {
        let mut out = x.data.as_ref().clone();
        let n = out.len() / x.shape[0];
        out.par_chunks_mut(n).enumerate().for_each(|(c, plane)| {
            for v in plane {
                *v = *v * scale.data[c] + bias.data[c];
            }
        });
        Array::new(&x.shape, out)
    }

    fn transpose(&self, x: &Array) -> Array {
        let (n, c) = x.rows();
        let mut out = vec![0f32; n * c];
        out.par_chunks_mut(n).enumerate().for_each(|(j, row)| {
            for (i, v) in row.iter_mut().enumerate() {
                *v = x.data[i * c + j];
            }
        });
        Array::new(&[c, n], out)
    }

    fn rows(&self, x: &Array, index: &[u32]) -> Array {
        let (_, c) = x.rows();
        let mut out = vec![0f32; index.len() * c];
        out.par_chunks_mut(c)
            .with_min_len(64)
            .zip(index.par_iter())
            .for_each(|(o, &i)| {
                if i != u32::MAX {
                    o.copy_from_slice(&x.data[i as usize * c..(i as usize + 1) * c]);
                }
            });
        Array::new(&[index.len(), c], out)
    }

    fn concat(&self, parts: &[&Array]) -> Array {
        let mut shape = parts[0].shape.clone();
        shape[0] = parts.iter().map(|p| p.shape[0]).sum();
        let mut data = Vec::with_capacity(shape.iter().product());
        for p in parts {
            data.extend_from_slice(&p.data);
        }
        Array::new(&shape, data)
    }

    fn conv(&self, x: &Array, w: &Array, b: Option<&Array>, pad: usize) -> Array {
        let [c, h, wide] = x.image();
        let k = w.shape[2];
        conv_with([h, wide], w, b, |y, px, col| {
            for (ch, col) in col.chunks_exact_mut(k * k).enumerate() {
                let plane = &x.data[ch * h * wide..(ch + 1) * h * wide];
                for i in 0..k {
                    let sy = (y + i).wrapping_sub(pad);
                    if sy >= h {
                        continue;
                    }
                    for j in 0..k {
                        let sx = (px + j).wrapping_sub(pad);
                        if sx < wide {
                            col[i * k + j] = plane[sy * wide + sx];
                        }
                    }
                }
            }
            debug_assert_eq!(col.len(), c * k * k);
        })
    }

    fn deform_conv(
        &self,
        x: &Array,
        offsets: &Array,
        weights: &Array,
        w: &Array,
        pad: usize,
    ) -> Array {
        let [_, h, wide] = x.image();
        let k = w.shape[2];
        let area = h * wide;
        conv_with([h, wide], w, None, |y, px, col| {
            let here = y * wide + px;
            for i in 0..k * k {
                let gain = weights.data[i * area + here];
                let sy = (y + i / k) as f32 - pad as f32 + offsets.data[2 * i * area + here];
                let sx = (px + i % k) as f32 - pad as f32 + offsets.data[(2 * i + 1) * area + here];
                let (y0, x0) = (sy.floor(), sx.floor());
                let (fy, fx) = (sy - y0, sx - x0);
                for (dy, dx, part) in [
                    (0.0, 0.0, (1.0 - fy) * (1.0 - fx)),
                    (0.0, 1.0, (1.0 - fy) * fx),
                    (1.0, 0.0, fy * (1.0 - fx)),
                    (1.0, 1.0, fy * fx),
                ] {
                    let (qy, qx) = (y0 + dy, x0 + dx);
                    if qy < 0.0 || qx < 0.0 || qy >= h as f32 || qx >= wide as f32 {
                        continue;
                    }
                    let at = qy as usize * wide + qx as usize;
                    for (ch, col) in col.chunks_exact_mut(k * k).enumerate() {
                        col[i] += x.data[ch * area + at] * part * gain;
                    }
                }
            }
        })
    }

    fn resize(&self, x: &Array, h: usize, w: usize) -> Array {
        let [c, sh, sw] = x.image();
        if (sh, sw) == (h, w) {
            return x.clone();
        }
        let step = |from: usize, to: usize| {
            if to > 1 {
                (from - 1) as f32 / (to - 1) as f32
            } else {
                0.0
            }
        };
        let (ky, kx) = (step(sh, h), step(sw, w));
        let mut out = vec![0f32; c * h * w];
        out.par_chunks_mut(h * w)
            .zip(x.data.par_chunks(sh * sw))
            .for_each(|(out, src)| {
                for (y, row) in out.chunks_exact_mut(w).enumerate() {
                    let fy = y as f32 * ky;
                    let y0 = (fy as usize).min(sh - 1);
                    let y1 = (y0 + 1).min(sh - 1);
                    let ty = fy - y0 as f32;
                    for (i, v) in row.iter_mut().enumerate() {
                        let fx = i as f32 * kx;
                        let x0 = (fx as usize).min(sw - 1);
                        let x1 = (x0 + 1).min(sw - 1);
                        let tx = fx - x0 as f32;
                        let top = src[y0 * sw + x0] * (1.0 - tx) + src[y0 * sw + x1] * tx;
                        let low = src[y1 * sw + x0] * (1.0 - tx) + src[y1 * sw + x1] * tx;
                        *v = top * (1.0 - ty) + low * ty;
                    }
                }
            });
        Array::new(&[c, h, w], out)
    }

    fn check(&self) -> Result<(), PhotoError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tous les rangements et toutes les petites tailles, comparés à la définition ; les bords
    /// des tableaux ne doivent pas bouger.
    #[test]
    fn products_match_the_definition() {
        for m in [1, 3, 5, 6, 9, 33] {
            for k in [1, 4, 6, 17, 64] {
                for n in [1, 5, 7, 40] {
                    let a: Vec<f32> = (0..m * k).map(|i| (i * 7 % 13) as f32 - 6.0).collect();
                    let b: Vec<f32> = (0..k * n).map(|i| (i * 5 % 11) as f32 - 5.0).collect();
                    for t in [false, true] {
                        let mut out = vec![1f32; m * n];
                        product(&mut out, t, [m, k, n], by_rows(&a, k), by_cols(&b, k), 0.0);
                        for i in 0..m {
                            for j in 0..n {
                                let want: f32 = (0..k).map(|x| a[i * k + x] * b[j * k + x]).sum();
                                let got = if t { out[j * m + i] } else { out[i * n + j] };
                                assert_eq!(got, want, "{m} {k} {n} {t}");
                            }
                        }
                    }
                }
            }
        }
    }
}
